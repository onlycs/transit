#![allow(unexpected_cfgs)]

use transit_core::oneof;

#[oneof]
pub struct User {
    pub id: u64,
}

fn main() {}
