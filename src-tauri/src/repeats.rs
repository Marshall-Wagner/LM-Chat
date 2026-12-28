// Notices when an agent keeps doing the same thing without getting anywhere.

use std::collections::{HashMap, HashSet};

/// What a step did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// Only looked at something.
    Looked,
    /// Ran a command that may have changed something.
    Acted,
    /// Changed a file or the image.
    Changed,
    Failed,
    /// The user did not allow it.
    Declined,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Fine,
    /// Tell the model that it is repeating itself.
    Warn(&'static str),
    Stuck,
}

#[derive(Default)]
pub struct Repeats {
    steps: HashSet<String>,
    /// How often a step had the same result, since something last changed.
    same: HashMap<String, u32>,
    /// How often a step failed or made its change in the same way, whatever happened in
    /// between. Numbers don't count, as error messages often contain times.
    ever: HashMap<String, u32>,
    failures: u32,
}

impl Repeats {
    /// `step` is the tool with its arguments.
    pub fn add(&mut self, step: &str, result: &str, effect: Effect) -> Verdict {
        let new = self.steps.insert(step.to_string());
        if effect == Effect::Changed || (effect == Effect::Acted && new) {
            self.same.clear();
        }
        let count = |counts: &mut HashMap<String, u32>, result: &str| {
            let count = counts.entry(format!("{step}\n{result}")).or_default();
            *count += 1;
            *count
        };
        let same = if effect == Effect::Changed { 1 } else { count(&mut self.same, result) };
        let ever = match effect {
            Effect::Looked | Effect::Acted => 0,
            _ => count(&mut self.ever, &result.replace(|c: char| c.is_ascii_digit(), "")),
        };
        match effect {
            Effect::Failed => self.failures += 1,
            Effect::Declined => {}
            _ => self.failures = 0,
        }

        if same >= 3 || ever >= 6 || self.failures >= 8 {
            Verdict::Stuck
        } else if same == 2 || ever >= 4 {
            Verdict::Warn("You have done exactly this before, with the same result. Doing it again will not help. Try something different, or tell the user what is in the way.")
        } else if self.failures >= 5 {
            Verdict::Warn("The last steps all failed. Stop and think about what is wrong, try something different, or tell the user what is in the way.")
        } else {
            Verdict::Fine
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Effect::*;

    /// W for a warning, S for stuck, . for fine.
    fn run(steps: &[(&str, &str, Effect)]) -> String {
        let mut repeats = Repeats::default();
        let verdict = |(step, result, effect): &(&str, &str, Effect)| match repeats.add(step, result, *effect) {
            Verdict::Fine => '.',
            Verdict::Warn(_) => 'W',
            Verdict::Stuck => 'S',
        };
        steps.iter().map(verdict).collect()
    }

    #[test]
    fn the_same_step_with_the_same_result() {
        assert_eq!(run(&[("ls", "a", Looked); 3]), ".WS");
        assert_eq!(run(&[("npm test", "failed", Failed); 3]), ".WS");
        assert_eq!(run(&[("npm run x", "ok", Acted); 3]), ".WS");
        // Going back and forth is the same thing.
        let (a, b) = (("read a", "1", Looked), ("read b", "2", Looked));
        assert_eq!(run(&[a, b, a, b, a]), "..WWS");
        let (a, b) = (("run a", "1", Acted), ("run b", "2", Acted));
        assert_eq!(run(&[a, b, a, b, a, b]), "...WWS");
    }

    #[test]
    fn progress_is_not_a_loop() {
        assert_eq!(run(&[("tail log", "10%", Looked), ("tail log", "20%", Looked), ("tail log", "30%", Looked)]), "...");
        let (edit, test) = (("edit", "ok", Looked), ("npm test", "passed", Acted));
        let edits: Vec<String> = (0..8).map(|n| format!("edit {n}")).collect();
        let steps: Vec<_> = edits.iter().flat_map(|e| [(e.as_str(), edit.1, Changed), test]).collect();
        assert_eq!(run(&steps), ".".repeat(16));
    }

    #[test]
    fn failing_again_after_every_change() {
        let edits: Vec<String> = (0..6).map(|n| format!("edit {n}")).collect();
        let results: Vec<String> = (0..6).map(|n| format!("1 failed in {n}.2 s")).collect();
        let steps: Vec<_> = (0..6).flat_map(|n| [(edits[n].as_str(), "ok", Changed), ("npm test", results[n].as_str(), Failed)]).collect();
        assert_eq!(run(&steps), ".......W.W.S");
        assert_eq!(run(&[("rotate", "turned", Changed); 6]), "...WWS");
    }

    #[test]
    fn many_different_failures() {
        let steps: Vec<String> = (0..8).map(|n| format!("wrong {n}")).collect();
        let steps: Vec<_> = steps.iter().map(|s| (s.as_str(), "error", Failed)).collect();
        assert_eq!(run(&steps), "....WWWS");
        assert_eq!(run(&[("rm x", "no", Declined); 3]), ".WS");
    }
}
