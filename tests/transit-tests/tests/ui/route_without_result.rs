#![allow(unexpected_cfgs)]

use transit_core::route;

route! {
    GetUser(u64) -> String;
}

fn main() {}
