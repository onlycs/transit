#![allow(unexpected_cfgs)]

use transit_core::{error, route};

error! {
    NotFound("not found");
}

route! {
    GetUser(u64) -> Result<String, NotFound>;
}

fn main() {}
