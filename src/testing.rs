//! Test doubles shared by the unit tests: a fake audio system and an in-memory saved output.

use crate::dongle::{DongleId, DongleKind};
use crate::switcher::{pick_output, AudioBackend, Device, SavedStore};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
pub struct World {
    pub devices: Vec<Device>,
    pub default: Option<String>,
    pub calls: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Mock(Rc<RefCell<World>>);

impl Mock {
    /// Add an output; `adapter` makes it the PlayStation Link adapter's.
    pub fn add(&self, id: &str, adapter: bool) {
        self.add_for(id, adapter.then_some(DongleKind::PsLink));
    }
    pub fn add_for(&self, id: &str, dongle: Option<DongleKind>) {
        self.0.borrow_mut().devices.push(Device { id: id.into(), name: id.into(), dongle, unit: None });
    }
    /// Add an output of one particular dongle of a model.
    pub fn add_unit(&self, id: &str, dongle: DongleKind, unit: &str) {
        self.0.borrow_mut().devices.push(Device { id: id.into(), name: id.into(), dongle: Some(dongle), unit: Some(unit.into()) });
    }
    pub fn remove(&self, id: &str) {
        self.0.borrow_mut().devices.retain(|d| d.id != id);
    }
    /// Windows changing the default by itself (plug-in or the user's choice).
    pub fn windows_sets_default(&self, id: &str) {
        self.0.borrow_mut().default = Some(id.into());
    }
    pub fn current(&self) -> Option<String> {
        self.0.borrow().default.clone()
    }
    pub fn calls(&self) -> Vec<String> {
        self.0.borrow().calls.clone()
    }
}

impl AudioBackend for Mock {
    fn default_render(&self) -> Option<Device> {
        let w = self.0.borrow();
        w.devices.iter().find(|d| Some(&d.id) == w.default.as_ref()).cloned()
    }
    fn list(&self) -> Vec<Device> {
        self.0.borrow().devices.clone()
    }
    fn find_dongle(&self, id: &DongleId) -> Option<Device> {
        pick_output(self.0.borrow().devices.iter(), id).cloned()
    }
    fn first_non_adapter(&self) -> Option<Device> {
        self.0.borrow().devices.iter().find(|d| d.dongle.is_none()).cloned()
    }
    fn set_default(&self, id: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        if !w.devices.iter().any(|d| d.id == id) {
            return Err(format!("no such device {id}"));
        }
        w.calls.push(id.to_string());
        w.default = Some(id.to_string());
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Mem(Rc<RefCell<Option<String>>>);
impl SavedStore for Mem {
    fn load(&self) -> Option<String> {
        self.0.borrow().clone()
    }
    fn save(&self, id: &str) {
        *self.0.borrow_mut() = Some(id.to_string());
    }
}


impl Mem {
    /// Reads the saved id without going through the trait (for assertions).
    pub fn load_for_test(&self) -> Option<String> {
        self.0.borrow().clone()
    }
}
