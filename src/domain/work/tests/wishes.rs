//! What the user wants at random.

use super::life::Life;
use crate::domain::work::*;

impl Life {
    /// What is hardest to follow at this moment.
    fn awkward_wish(&self) -> Option<Wish> {
        let is_open = self.work.step.is_some();
        match self.work.hold {
            Some(Hold::TakenOver) => Some(Wish::HandBack(self.world.folder.clone())),
            // The step may have ended well, but this came after it.
            Some(Hold::Paused) if is_open => Some(Wish::SendBack(format!("Wish {}", self.orders))),
            // An agent that was cut short has begun an order.
            _ if !self.work.begun.is_empty() => Some(Wish::TakeOver),
            _ if self.work.tree().is_none() => Some(Wish::TakeOver),
            _ => None,
        }
    }

    pub fn random_wish(&mut self) -> Wish {
        self.orders += 1;
        let ids = match &self.work.hold {
            Some(Hold::Weakened(ids)) => ids[..1].to_vec(),
            _ => vec![WeakId("other".into())],
        };
        if self.random.u8(..60) == 0 {
            return Wish::Drop;
        }
        if self.random.bool()
            && let Some(wish) = self.awkward_wish()
        {
            return wish;
        }
        let wishes = [
            Wish::Pause,
            Wish::Pause,
            Wish::Go,
            Wish::Go,
            Wish::CheckAgain,
            Wish::TakeOver,
            Wish::HandBack(self.world.folder.clone()),
            Wish::Accept(ids),
            Wish::Undo,
            Wish::SendBack(format!("Wish {}", self.orders)),
            Wish::Sent,
        ];
        wishes[self.random.usize(..wishes.len())].clone()
    }
}
