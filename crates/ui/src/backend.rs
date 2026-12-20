use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_channel::mpsc::UnboundedReceiver;
use maildowze_core::{Command, Event};

/// Lien avec ce qui gère les boîtes mail : le programme lui-même, ou le PC pour la future PWA.
#[derive(Clone)]
pub struct Backend {
    pub commands: Callback<Command>,
    events: Rc<RefCell<Option<UnboundedReceiver<Event>>>>,
}

impl Backend {
    pub fn new(commands: Callback<Command>, events: UnboundedReceiver<Event>) -> Self {
        Self {
            commands,
            events: Rc::new(RefCell::new(Some(events))),
        }
    }

    pub(crate) fn take_events(&self) -> Option<UnboundedReceiver<Event>> {
        self.events.borrow_mut().take()
    }
}
