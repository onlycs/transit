#![allow(unexpected_cfgs)]

use transit_core::record;

#[record]
pub enum Shape {
    Dot,
}

fn main() {}
