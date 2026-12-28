// What models cost: a public price list, prices the user typed in, and the cost of a reply.

use crate::db::{now_ms, Db, ProviderRow};
use crate::providers::{Usage, KNOWN_SERVICES};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

const LIST_URL: &str = "https://models.dev/api.json";
const LIST_KEY: &str = "price_list";

/// US dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    /// Input the server still had from the request before. Costs the same as other
    /// input if this is not known.
    #[serde(default)]
    pub cached: Option<f64>,
}

impl Price {
    const FREE: Price = Price { input: 0.0, output: 0.0, cached: None };

    pub fn cost(&self, usage: &Usage) -> f64 {
        let cached = usage.cached.clamp(0, usage.input);
        let input = (usage.input - cached) as f64 * self.input + cached as f64 * self.cached.unwrap_or(self.input);
        (input + usage.output as f64 * self.output) / 1e6
    }

    fn valid(&self) -> bool {
        [self.input, self.output, self.cached.unwrap_or(0.0)].iter().all(|n| n.is_finite() && *n >= 0.0)
    }
}

/// What the list says about a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    #[serde(flatten)]
    pub price: Price,
    pub context: Option<usize>,
    pub vision: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PriceList {
    pub fetched_at: i64,
    /// Models by the address of the service, as returned by `address`.
    services: HashMap<String, HashMap<String, Listed>>,
}

/// An address without the parts that people write differently.
fn address(base_url: &str) -> String {
    let url = base_url.trim().trim_end_matches('/').to_lowercase();
    let url = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    url.strip_suffix("/v1").unwrap_or(url).to_string()
}

impl PriceList {
    /// Download the current list. Nothing about the user is sent.
    pub async fn download() -> Result<Self, String> {
        let failed = |e: reqwest::Error| format!("Could not get the price list: {}", e.without_url());
        let client = reqwest::Client::builder().timeout(Duration::from_secs(90)).build().map_err(failed)?;
        let resp = client.get(LIST_URL).send().await.and_then(|r| r.error_for_status()).map_err(failed)?;
        let list = Self::parse(&resp.json().await.map_err(failed)?);
        if list.models() == 0 { Err("The price list was empty.".into()) } else { Ok(list) }
    }

    fn parse(all: &Value) -> Self {
        let mut services: HashMap<String, HashMap<String, Listed>> = HashMap::new();
        for (id, service) in all.as_object().into_iter().flatten() {
            let known = KNOWN_SERVICES.iter().find(|(name, _)| name == id).map(|(_, url)| *url);
            let Some(url) = known.or(service["api"].as_str()).filter(|url| !url.contains('$') && !is_local(url)) else { continue };
            let models = services.entry(address(url)).or_default();
            for (name, model) in service["models"].as_object().into_iter().flatten() {
                let cost = &model["cost"];
                let (Some(input), Some(output)) = (cost["input"].as_f64(), cost["output"].as_f64()) else { continue };
                let price = Price { input, output, cached: cost["cache_read"].as_f64() };
                if !price.valid() {
                    continue;
                }
                models.entry(name.clone()).or_insert(Listed {
                    price,
                    context: model["limit"]["context"].as_u64().filter(|n| *n > 0).map(|n| n as usize),
                    vision: model["modalities"]["input"].as_array().is_some_and(|kinds| kinds.iter().any(|k| k == "image")),
                });
            }
        }
        services.retain(|_, models| !models.is_empty());
        Self { fetched_at: now_ms(), services }
    }

    /// The saved list. Empty if it was never downloaded.
    pub fn load(db: &Db) -> Self {
        db.get_setting(LIST_KEY).ok().flatten().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, db: &Db) -> Result<(), String> {
        db.set_setting(LIST_KEY, &serde_json::to_string(self).map_err(|e| e.to_string())?)
    }

    pub fn models(&self) -> usize {
        self.services.values().map(HashMap::len).sum()
    }

    /// Everything a service offers, if the list knows it.
    pub fn service(&self, base_url: &str) -> Option<&HashMap<String, Listed>> {
        self.services.get(&address(base_url))
    }

    pub fn find(&self, base_url: &str, model: &str) -> Option<&Listed> {
        let models = self.service(base_url)?;
        let model = model.strip_prefix("models/").unwrap_or(model); // Google
        models.get(model).or_else(|| {
            // Services also offer each version by its date, such as gpt-5.2-2025-12-11.
            let is_date = |text: &str| text.chars().all(|c| c.is_ascii_digit() || c == '-') && text.chars().filter(char::is_ascii_digit).count() >= 4;
            model.match_indices('-').find(|(at, _)| is_date(&model[at + 1..])).and_then(|(at, _)| models.get(&model[..at]))
        })
    }
}

/// Whether an address is on this computer or in the home network, where use is free.
pub fn is_local(base_url: &str) -> bool {
    let url = base_url.trim().to_lowercase();
    let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        Err(_) => !host.contains('.') || [".local", ".lan", ".home", ".internal", ".localhost"].iter().any(|end| host.ends_with(end)),
    }
}

fn own_key(provider: i64, model: &str) -> String {
    format!("price:{provider}:{model}")
}

/// None removes the user's price, so the one from the list applies again.
pub fn set_own(db: &Db, provider: i64, model: &str, price: Option<Price>) -> Result<(), String> {
    if price.is_some_and(|p| !p.valid()) {
        return Err("A price can't be negative.".into());
    }
    let text = price.map(|p| serde_json::to_string(&p)).transpose().map_err(|e| e.to_string())?;
    db.set_setting(&own_key(provider, model), &text.unwrap_or_default())
}

/// What a model costs and where the price is from: own, local or list. None if not known.
pub fn price_of(db: &Db, provider: &ProviderRow, model: &str) -> Option<(Price, &'static str)> {
    let own = db.get_setting(&own_key(provider.id, model)).ok().flatten();
    if let Some(price) = own.and_then(|text| serde_json::from_str(&text).ok()) {
        return Some((price, "own"));
    }
    if is_local(&provider.base_url) {
        return Some((Price::FREE, "local"));
    }
    PriceList::load(db).find(&provider.base_url, model).map(|listed| (listed.price, "list"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;
    use serde_json::json;

    fn sample() -> PriceList {
        PriceList::parse(&json!({
            "openai": { "models": {
                "gpt-5.2": { "cost": { "input": 1.75, "output": 14, "cache_read": 0.175 }, "limit": { "context": 400000 }, "modalities": { "input": ["text", "image"] } },
                "gpt-image": { "limit": { "context": 0 } },
                "broken": { "cost": { "input": -1, "output": 2 } },
            } },
            "zai": { "api": "https://api.z.ai/api/paas/v4", "models": { "glm-5.4": { "cost": { "input": 1.4, "output": 4.4 }, "modalities": { "input": ["text"] } } } },
            "plan": { "api": "https://api.z.ai/api/coding/paas/v4", "models": { "glm-5.4": { "cost": { "input": 0, "output": 0 } } } },
            "lmstudio": { "api": "http://127.0.0.1:1234/v1", "models": { "x": { "cost": { "input": 0, "output": 0 } } } },
            "azure": { "api": "https://${NAME}.azure.com/v1", "models": { "x": { "cost": { "input": 1, "output": 1 } } } },
        }))
    }

    fn provider(id: i64, base_url: &str) -> ProviderRow {
        ProviderRow { id, name: "p".into(), base_url: base_url.into(), api_key_enc: String::new(), kind: String::new() }
    }

    #[test]
    fn the_list_is_matched_by_address() {
        let list = sample();
        assert_eq!(list.models(), 3);
        let found = list.find("https://api.openai.com/v1/", "gpt-5.2").unwrap();
        assert_eq!((found.context, found.vision, found.price.cached), (Some(400_000), true, Some(0.175)));
        assert_eq!(list.find("https://API.openai.com", "gpt-5.2-2025-12-11"), Some(found));
        assert_eq!(list.find("https://api.openai.com/v1", "gpt-5"), None);
        assert_eq!(list.find("https://api.openai.com/v1", "gpt-5.2-pro"), None);
        assert_eq!(list.find("https://api.z.ai/api/paas/v4", "glm-5.4").unwrap().price.input, 1.4);
        assert_eq!(list.find("https://api.z.ai/api/coding/paas/v4", "glm-5.4").unwrap().price.input, 0.0);
        assert!(list.service("http://127.0.0.1:1234/v1").is_none() && list.service("https://other.example/v1").is_none());
    }

    #[test]
    fn costs() {
        let price = Price { input: 2.0, output: 10.0, cached: Some(0.5) };
        let usage = Usage { input: 1_000_000, cached: 400_000, output: 100_000 };
        assert!((price.cost(&usage) - (1.2 + 0.2 + 1.0)).abs() < 1e-9);
        assert!((Price { cached: None, ..price }.cost(&usage) - 3.0).abs() < 1e-9);
        assert_eq!(Price::FREE.cost(&usage), 0.0);
    }

    #[test]
    fn own_prices_win() {
        let tmp = TempDb::new("prices");
        let db = tmp.open();
        let (cloud, home, other) = (provider(1, "https://api.openai.com/v1"), provider(2, "http://localhost:1234/v1"), provider(3, "https://ai.example/v1"));
        assert_eq!(price_of(&db, &cloud, "gpt-5.2"), None);
        sample().save(&db).unwrap();
        assert_eq!(price_of(&db, &cloud, "gpt-5.2").unwrap().1, "list");
        assert_eq!(price_of(&db, &home, "any"), Some((Price::FREE, "local")));
        assert_eq!(price_of(&db, &other, "any"), None);

        let own = Price { input: 1.0, output: 2.0, cached: None };
        for p in [&cloud, &home, &other] {
            set_own(&db, p.id, "gpt-5.2", Some(own)).unwrap();
            assert_eq!(price_of(&db, p, "gpt-5.2"), Some((own, "own")));
        }
        set_own(&db, 1, "gpt-5.2", None).unwrap();
        assert_eq!(price_of(&db, &cloud, "gpt-5.2").unwrap().1, "list");
        assert!(set_own(&db, 1, "m", Some(Price { input: -1.0, ..own })).is_err());
        assert!(set_own(&db, 1, "m", Some(Price { output: f64::NAN, ..own })).is_err());
    }

    #[test]
    fn local_addresses() {
        for url in ["http://localhost:1234/v1", "127.0.0.1:1234", "http://192.168.1.20:1234/v1", "http://10.0.0.5", "http://[::1]:1234/v1", "http://my-pc:1234", "http://nas.local/v1"] {
            assert!(is_local(url), "{url}");
        }
        for url in ["https://api.openai.com/v1", "https://192.168.1.20.example.com", "http://8.8.8.8/v1", "https://api.z.ai/api/paas/v4", "http://172.32.0.1"] {
            assert!(!is_local(url), "{url}");
        }
    }
}
