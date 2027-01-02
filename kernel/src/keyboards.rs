//! The drivers for keyboards on USB. The kernel starts one for each controller, before there is a prompt, and
//! again if one crashes: without a keyboard, nobody could ask for that.
use super::{one, Answer, Ending, Error, Kernel, Thing};
use crate::{apps::KEYBOARDS, NAME};
use abi::{key, text, KEYS};
use alloc::{format, string::String, vec::Vec};
use hal::{Device, Held, TICKS_PER_SECOND};

/// How long the prompt waits for the first look at what is plugged in.
const PATIENCE: u64 = 8 * TICKS_PER_SECOND;
/// A driver that ran for so long wasn't stopped by what it found when it started.
const SOUND: u64 = 60 * TICKS_PER_SECOND;

pub struct Controller {
    pub device: Device,
    /// The number of its driver's container, and since when that runs.
    driver: Option<(u64, u64)>,
    /// When to start the next driver. None once there is no use in it.
    next: Option<u64>,
    /// How often drivers crashed one soon after the other.
    crashes: u32,
    /// How many keyboards it had at the first look.
    found: Option<u64>,
}
impl Controller {
    pub fn all() -> Vec<Controller> {
        hal::find_usb().into_iter().map(|device| Controller { device, driver: None, next: Some(0), crashes: 0, found: None }).collect()
    }
    /// Whether there is no more to wait for before the prompt.
    fn is_settled(&self) -> bool {
        self.found.is_some() || self.crashes > 0 || self.next.is_none() && self.driver.is_none()
    }
}

impl Kernel {
    pub(super) fn is_driver(&self, id: u64) -> bool {
        self.usb.iter().any(|c| c.driver.is_some_and(|d| d.0 == id))
    }
    pub(super) fn start_drivers(&mut self) {
        for number in 0..self.usb.len() {
            let now = hal::ticks();
            if self.usb[number].next.is_none_or(|next| now < next) {
                continue;
            }
            let things = [Thing::Screen, Thing::Usb { number }].into_iter().map(|t| (t, [0; abi::NAME])).collect();
            let id = self.launch(None, &KEYBOARDS, String::new(), things).ok().and_then(|place| self.containers[place].as_ref()).map(|c| c.id);
            let c = &mut self.usb[number];
            c.driver = id.map(|id| (id, now));
            // Without room for it, try again in a while.
            c.next = if id.is_some() { None } else { Some(now + TICKS_PER_SECOND) };
        }
    }
    /// A container is about to end. If it is a driver that crashed, there will be another.
    pub(super) fn note_ending(&mut self, place: usize, ending: Ending) {
        let Some(id) = self.containers[place].as_ref().map(|c| c.id) else { return };
        let Some(c) = self.usb.iter_mut().find(|c| c.driver.is_some_and(|d| d.0 == id)) else { return };
        let since = c.driver.take().map_or(0, |d| d.1);
        // It ends by itself when it can't use the controller.
        if ending == Ending::Exited(0) {
            return;
        }
        let now = hal::ticks();
        c.crashes = if now - since > SOUND { 1 } else { c.crashes + 1 };
        c.next = Some(now + (TICKS_PER_SECOND / 4 << c.crashes.min(7)));
    }
    pub(super) fn is_settled(&self) -> bool {
        hal::ticks() > PATIENCE || self.usb.iter().all(Controller::is_settled)
    }
    /// What to say about the keyboard above the first prompt.
    pub(super) fn keyboard_advice(&self) -> String {
        let found: u64 = self.usb.iter().filter_map(|c| c.found).sum();
        let chosen = hal::choices();
        let why = if chosen.iommu {
            "You chose to start without holding devices back, and I don't use USB then"
        } else if chosen.usb {
            "You chose to leave USB to the firmware"
        } else if self.usb.is_empty() {
            "I found no USB controller that I can use"
        } else if hal::devices_held() == Held::None {
            "I only use USB on a computer that keeps devices away from memory that isn't theirs. In its firmware's settings, look for VT-d or AMD-Vi and switch it on"
        } else {
            "I found no keyboard on USB. You can still plug one in, or start again and press K when I ask"
        };
        match (found, hal::has_keyboard(), hal::has_serial()) {
            (1.., ..) => String::new(),
            // The chip for an older keyboard can be there without one.
            (0, true, _) => format!("{}If typing does nothing: {why}.{}\n", text::DIM, text::PLAIN),
            (0, false, true) => format!("You can only type through the serial port so far. {why}.\n"),
            (0, false, false) => format!("{NAME} has no keyboard so far. {why}.\n"),
        }
    }

    /// TYPE. Whoever controls the controller could make up what a keyboard says, so this gives a driver no more than it has.
    pub(super) fn type_keys(&mut self, i: usize, number: usize, a: [u64; 6]) -> Answer {
        self.check_driver(i, number)?;
        if a[2] > KEYS as u64 {
            return Err(Error::BadRequest);
        }
        let keys = self.read_bytes(i, a[1], a[2])?;
        if !keys.iter().all(|k| key::exists(*k)) {
            return Err(Error::BadRequest);
        }
        for key in keys {
            self.interrupted |= self.input.add(key);
        }
        Ok(one(0))
    }
    /// LOOKED.
    pub(super) fn note_keyboards(&mut self, i: usize, number: usize, count: u64) -> Answer {
        self.check_driver(i, number)?;
        self.usb[number].found.get_or_insert(count.min(u8::MAX as u64));
        Ok(one(0))
    }
    /// Only whoever is in control of the controller right now.
    fn check_driver(&self, i: usize, number: usize) -> Result<(), Error> {
        let device = self.usb.get(number).ok_or(Error::NotAllowed)?.device;
        if self.answers_for(i, device) { Ok(()) } else { Err(Error::NotAllowed) }
    }
}
