#![no_std]
#![no_main]

mod session;
rt::app!(session::run);
