//! Reads the keyboards on one USB controller. The kernel starts one of these for each controller.
//!
//! It has the controller and the screen, and no more. It only asks devices what they are, and sets up those that are
//! keyboards, or hubs with keyboards on them. Everything else that is plugged in stays as it is.
#![no_std]
#![no_main]

mod controller;
mod devices;

use controller::{Controller, Trouble};
use devices::Devices;
use rt::{say, App};
rt::app!(main);

/// How many times 10 ms the first look goes on while there is no keyboard. Some take their time.
const PATIENCE: usize = 100;

fn main(app: App) {
    let (Some(usb), Some(screen)) = (app.usb, app.screen) else { return };
    let controller = match Controller::open(usb) {
        Ok(controller) => controller,
        // The kernel says it where nothing protects the computer from devices. Or there is nothing to say.
        Err(None) => return,
        // It won't be any better next time.
        Err(Some(why)) => return say!(screen, "I can't use one of this computer's USB controllers: {why}."),
    };
    let mut devices = Devices::new(controller);
    let mut looked = false;
    for round in 0.. {
        match devices.round() {
            Ok(()) => {}
            // Start afresh, with everything reset. The kernel sees to that.
            Err(Trouble::Controller) => rt::exit(1),
            Err(Trouble::Device) => {}
        }
        if !looked && (devices.keyboards() > 0 || round >= PATIENCE) {
            looked = true;
            let _ = usb.looked(devices.keyboards());
        }
    }
}
