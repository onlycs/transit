#![allow(unexpected_cfgs)]

use transit_core::record;

#[record(no_debugg)]
pub struct User {
    pub id: u64,
}

fn main() {}
