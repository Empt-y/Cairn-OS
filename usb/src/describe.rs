//! What a device says about itself. From the USB specification 2.0, chapters 9 and 11, and HID 1.11, chapter 4.

/// The class of hubs.
pub const HUB: u8 = 9;

/// How to talk to the one part of a device that we use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// The number of the set-up that has this part, and of the part itself.
    pub configuration: u8,
    pub interface: u8,
    /// Where the device reports by itself: its number, from 1 to 15, how many bytes at once, and how often, in the device's own measure.
    pub endpoint: u8,
    pub packet: u16,
    pub interval: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What { Keyboard, Hub }

/// Look for a keyboard, or for a hub's own part, in a device's description of a set-up. If a device has several, this is the first.
///
/// Only keyboards that know the simple form for firmware count, which nearly all do: it has the same meaning for all of them.
pub fn find(description: &[u8], what: What) -> Option<Way> {
    let wanted: &[u8] = match what {
        What::Keyboard => &[3, 1, 1],
        What::Hub => &[HUB],
    };
    let &[_, 2, _, _, _, configuration, ..] = description else { return None };
    let mut rest = description;
    let mut interface = None;
    // Each part starts with its length and its kind.
    while let &[length, kind, ..] = rest {
        let part = rest.get(..length as usize).filter(|p| p.len() >= 2)?;
        rest = &rest[part.len()..];
        match (kind, part) {
            // Only the first form of each interface, which is the one that is on by itself.
            (4, &[_, _, number, 0, _, ref class @ ..]) => interface = class.starts_with(wanted).then_some(number),
            (4, _) => interface = None,
            (5, &[_, _, address, attributes, low, high, interval, ..]) => {
                let packet = u16::from_le_bytes([low, high]) & 0x7FF;
                let Some(interface) = interface else { continue };
                // It sends, by itself.
                if address & 0x80 != 0 && address & 15 != 0 && attributes & 3 == 3 && (1..=1024).contains(&packet) {
                    return Some(Way { configuration, interface, endpoint: address & 15, packet, interval });
                }
            }
            _ => {}
        }
    }
    None
}

/// What a device is asked while it is set up: 8 bytes.
pub type Request = [u8; 8];
const fn request(kind: u8, what: u8, value: u16, index: u16, length: u16) -> Request {
    let (v, i, l) = (value.to_le_bytes(), index.to_le_bytes(), length.to_le_bytes());
    [kind, what, v[0], v[1], i[0], i[1], l[0], l[1]]
}
pub const fn about_device(length: u16) -> Request { request(0x80, 6, 0x0100, 0, length) }
/// The first set-up. Few devices have another.
pub const fn about_configuration(length: u16) -> Request { request(0x80, 6, 0x0200, 0, length) }
pub const fn configure(configuration: u8) -> Request { request(0, 9, configuration as u16, 0, 0) }
/// Use the simple form of reports.
pub const fn simple_reports(interface: u8) -> Request { request(0x21, 0x0B, 0, interface as u16, 0) }
/// Report only when something changes.
pub const fn only_changes(interface: u8) -> Request { request(0x21, 0x0A, 0, interface as u16, 0) }
/// The endpoint that it reports at may go on.
pub const fn forget_halt(endpoint: u8) -> Request { request(2, 1, 0, 0x80 | endpoint as u16, 0) }
pub const fn about_hub(length: u16) -> Request { request(0xA0, 6, 0x2900, 0, length) }
pub const fn port_state(port: u8) -> Request { request(0xA3, 0, 0, port as u16, 4) }
pub const fn set_port(port: u8, what: u16) -> Request { request(0x23, 3, what, port as u16, 0) }
pub const fn clear_port(port: u8, what: u16) -> Request { request(0x23, 1, what, port as u16, 0) }
/// What can be set or cleared at a hub's port.
pub const RESET: u16 = 4;
pub const POWER: u16 = 8;
/// What has changed there, from here on, in the order of the bits in `Port::changes`.
pub const CHANGES: u16 = 16;

/// The state of a hub's port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port { pub connected: bool, pub enabled: bool, pub resetting: bool, pub speed: Speed, pub changes: u16 }
impl Port {
    pub fn new(state: [u8; 4]) -> Port {
        let [now, changes] = [[state[0], state[1]], [state[2], state[3]]].map(u16::from_le_bytes);
        let speed = if now >> 9 & 1 == 1 { Speed::Low } else if now >> 10 & 1 == 1 { Speed::High } else { Speed::Full };
        Port { connected: now & 1 == 1, enabled: now >> 1 & 1 == 1, resetting: now >> 4 & 1 == 1, speed, changes: changes & 31 }
    }
}
/// The speeds that a keyboard can have, with the numbers that a controller uses for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Speed { Full = 1, Low = 2, High = 3 }
impl Speed {
    pub fn from_number(number: u32) -> Option<Speed> {
        [Speed::Full, Speed::Low, Speed::High].into_iter().find(|s| *s as u32 == number)
    }
}
