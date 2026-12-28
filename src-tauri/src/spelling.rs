// "Did you mean" suggestions for misspelled names.

/// Up to three candidates that `word` may be a misspelling or a short form of, best
/// first. Case and `.exe` don't count.
pub fn closest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let word = plain(word);
    let mut found: Vec<_> = candidates
        .into_iter()
        .filter_map(|c| {
            let name = plain(c);
            let edits = distance(&word, &name);
            let rank = match () {
                _ if edits == 0 || only_digits_differ(&word, &name) => return None,
                _ if edits <= (word.len() / 4).max(1) && word.len() > 1 => edits * 2,
                _ if short_form(&word, &name) => 3,
                _ => return None,
            };
            let same_letters = sorted(&word) == sorted(&name);
            Some(((rank, !same_letters, word.first() != name.first(), name.len(), c), c))
        })
        .collect();
    found.sort();
    found.dedup_by(|a, b| plain(a.1) == plain(b.1));
    found.into_iter().take(3).map(|(_, c)| c).collect()
}

/// " Did you mean a, b or c?", or nothing without suggestions.
pub fn did_you_mean(suggestions: &[impl AsRef<str>]) -> String {
    let names: Vec<&str> = suggestions.iter().map(AsRef::as_ref).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => format!(" Did you mean {last}?"),
        Some((last, rest)) => format!(" Did you mean {} or {last}?", rest.join(", ")),
    }
}

fn plain(name: &str) -> Vec<char> {
    let name = name.to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).chars().collect()
}

fn sorted(word: &[char]) -> Vec<char> {
    let mut letters = word.to_vec();
    letters.sort_unstable();
    letters
}

/// `test1.py` and `test2.py` are different files, not a misspelling.
fn only_digits_differ(a: &[char], b: &[char]) -> bool {
    let letters = |word: &[char]| word.iter().filter(|c| !c.is_ascii_digit()).copied().collect::<Vec<_>>();
    a.iter().chain(b).any(char::is_ascii_digit) && letters(a) == letters(b)
}

/// `sshot` for `screenshot`: the same first letter, and the others in the same order.
fn short_form(word: &[char], name: &[char]) -> bool {
    let mut rest = name.iter();
    word.len() >= 3 && word.len() * 3 >= name.len() && word.first() == name.first() && word.iter().all(|c| rest.any(|n| n == c))
}

/// Letters to add, remove, replace or swap with their neighbor to get from `a` to `b`.
fn distance(a: &[char], b: &[char]) -> usize {
    if a.len().abs_diff(b.len()) > a.len() {
        return usize::MAX / 4;
    }
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = match (i, j) {
                (0, _) => j,
                (_, 0) => i,
                _ => {
                    let replaced = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                    let best = replaced.min(rows[i - 1][j] + 1).min(rows[i][j - 1] + 1);
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { best.min(rows[i - 2][j - 2] + 1) } else { best }
                }
            };
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_misspellings_and_short_forms() {
        let commands = ["Get-ChildItem", "gci", "gi", "git.exe", "git-lfs.exe", "node.exe", "npm.cmd", "python.exe", "screenshot", "Screenshot.png"];
        assert_eq!(closest("gti", commands)[0], "git.exe");
        assert_eq!(closest("sshot", commands)[0], "screenshot");
        assert_eq!(closest("sshot.png", commands), ["Screenshot.png"]);
        assert_eq!(closest("pyhton", commands), ["python.exe"]);
        assert_eq!(closest("Get-ChildItme", commands), ["Get-ChildItem"]);
        assert!(closest("banana", commands).is_empty());
        assert!(closest("GIT", ["git.exe"]).is_empty(), "nothing to correct");
        assert!(closest("test2.py", ["test1.py", "test.py"]).is_empty());
        assert!(closest("", commands).is_empty() && closest("x", ["y"]).is_empty());
    }

    #[test]
    fn suggestions_as_a_sentence() {
        assert_eq!(did_you_mean(&[] as &[&str]), "");
        assert_eq!(did_you_mean(&["a"]), " Did you mean a?");
        assert_eq!(did_you_mean(&["a", "b", "c"]), " Did you mean a, b or c?");
    }
}
