#![no_std]
#![no_main]

use rt::{say, App};
rt::app!(main);

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July",
                            "August", "September", "October", "November", "December"];

fn main(app: App) {
    let Some(screen) = app.screen else { return };
    match app.clock.map(|c| c.now()) {
        Some(Ok(t)) => {
            let month = MONTHS.get(t.month as usize - 1).unwrap_or(&"?");
            say!(screen, "{} {month} {}, {:02}:{:02}:{:02}", t.day, t.year, t.hour, t.minute, t.second)
        }
        _ => say!(screen, "I wasn't given the clock, so I can't tell you the time."),
    }
}
