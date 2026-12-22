#![no_std]
#![no_main]

use rt::{say, text, App};
rt::app!(main);

fn main(app: App) {
    let Some(screen) = app.screen else { return };
    say!(screen, "{}Hello!{} I am running in my own container.", text::ACCENT, text::PLAIN);
    say!(screen, "All I was given is permission to: {}.", app.holds().join(", "));
    say!(screen, "I can't see your files, the clock, or any other app.");
}
