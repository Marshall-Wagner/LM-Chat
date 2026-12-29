// Replies being written right now: stopping them, and asking the user for permission.

use crate::folder_tools::Answer;
use futures_util::future::{AbortHandle, AbortRegistration};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::oneshot;

#[derive(Default)]
pub struct Runs(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    active: HashMap<i64, AbortHandle>,
    /// Question id and where the answer goes, by conversation.
    waiting: HashMap<i64, (u64, oneshot::Sender<Answer>)>,
    last_id: u64,
}

/// Marks a conversation as busy until dropped.
pub struct Running<'a> {
    runs: &'a Runs,
    conversation: i64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut inner = self.runs.0.lock().unwrap();
        inner.active.remove(&self.conversation);
        inner.waiting.remove(&self.conversation);
    }
}

impl Runs {
    pub fn begin(&self, conversation: i64) -> Result<(Running<'_>, AbortRegistration), String> {
        let mut inner = self.0.lock().unwrap();
        if inner.active.contains_key(&conversation) {
            return Err("A reply is still being written here.".into());
        }
        let (handle, registration) = AbortHandle::new_pair();
        inner.active.insert(conversation, handle);
        Ok((Running { runs: self, conversation }, registration))
    }

    pub fn stop(&self, conversation: i64) {
        if let Some(handle) = self.0.lock().unwrap().active.get(&conversation) {
            handle.abort();
        }
    }

    pub fn stop_all(&self) {
        self.0.lock().unwrap().active.values().for_each(AbortHandle::abort);
    }

    /// Whether nothing is running, including replies that were stopped but not saved yet.
    pub fn is_idle(&self) -> bool {
        self.0.lock().unwrap().active.is_empty()
    }

    /// Whether a reply is making progress, and not waiting for the user.
    pub fn is_writing(&self) -> bool {
        let inner = self.0.lock().unwrap();
        inner.active.keys().any(|conversation| !inner.waiting.contains_key(conversation))
    }

    /// Register a question. Returns its id and where the answer arrives.
    pub fn ask(&self, conversation: i64) -> (u64, oneshot::Receiver<Answer>) {
        let (sender, receiver) = oneshot::channel();
        let mut inner = self.0.lock().unwrap();
        inner.last_id += 1;
        let id = inner.last_id;
        inner.waiting.insert(conversation, (id, sender));
        (id, receiver)
    }

    /// The id has to match, so a late click can't answer a newer question.
    pub fn answer(&self, conversation: i64, id: u64, answer: Answer) -> Result<(), String> {
        let mut inner = self.0.lock().unwrap();
        match inner.waiting.remove(&conversation) {
            Some((waiting, sender)) if waiting == id => sender.send(answer).map_err(|_| "This was stopped already.".into()),
            other => {
                other.map(|question| inner.waiting.insert(conversation, question));
                Err("This question is no longer open.".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reply_at_a_time() {
        let runs = Runs::default();
        let (running, registration) = runs.begin(1).unwrap();
        assert!(runs.begin(1).is_err() && runs.begin(2).is_ok());
        runs.stop(1);
        assert!(registration.handle().is_aborted());
        drop(running);
        assert!(runs.begin(1).is_ok());
    }

    #[test]
    fn a_question_is_not_progress() {
        let runs = Runs::default();
        assert!(runs.is_idle() && !runs.is_writing());
        let (running, _registration) = runs.begin(1).unwrap();
        assert!(!runs.is_idle() && runs.is_writing());
        let (id, _answer) = runs.ask(1);
        assert!(!runs.is_idle() && !runs.is_writing());
        runs.answer(1, id, Answer::Once).unwrap();
        assert!(runs.is_writing());
        drop(running);
        assert!(runs.is_idle() && !runs.is_writing());
    }

    #[test]
    fn answers_only_reach_their_own_question() {
        let runs = Runs::default();
        let (running, _registration) = runs.begin(1).unwrap();
        let (old, _) = runs.ask(1);
        let (new, mut receiver) = runs.ask(1);
        assert!(runs.answer(1, old, Answer::Once).is_err());
        assert!(runs.answer(2, new, Answer::Once).is_err());
        assert!(receiver.try_recv().is_err());
        runs.answer(1, new, Answer::No).unwrap();
        assert_eq!(receiver.try_recv(), Ok(Answer::No));
        assert!(runs.answer(1, new, Answer::Once).is_err());

        let (id, mut receiver) = runs.ask(1);
        drop(running);
        assert!(runs.answer(1, id, Answer::Once).is_err() && receiver.try_recv().is_err());
    }
}
