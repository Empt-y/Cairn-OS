#![no_std]
#![no_main]

use rt::{ask, say, App};
rt::app!(main);

fn main(app: App) {
    let (Some(screen), Some(keyboard)) = (app.screen, app.keyboard) else { return };
    say!(screen, "I'm thinking of a number from 1 to 100.");
    // Where the system put this app is random, which is enough for a game.
    let secret = (&raw const SOMEWHERE as usize / 4096) % 100 + 1;
    let mut tries = 0;
    loop {
        ask!(screen, "Your guess: ");
        let Ok(line) = keyboard.line(&screen, &[]) else { return };
        let Ok(guess) = line.trim().parse::<usize>() else {
            say!(screen, "Type a number, or press Ctrl+C to stop.");
            continue;
        };
        tries += 1;
        if guess < secret {
            say!(screen, "Higher.");
        } else if guess > secret {
            say!(screen, "Lower.");
        } else {
            say!(screen, "That's it! You took {tries} {}.", if tries == 1 { "guess" } else { "guesses" });
            return;
        }
    }
}
static SOMEWHERE: u8 = 0;
