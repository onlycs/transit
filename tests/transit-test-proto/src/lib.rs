//! The protocol the tests use.

use transit_core::{constvar, dispatch, error, oneof, record, route};

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

#[constvar]
pub const PROTOCOL_VERSION: u32 = 3;

#[constvar]
pub const GREETING: &str = "hello";

error! {
    Nope("nope");
    NotFound("no user {id}") { id: u64 };

    TestError = Nope;
    LookupError = NotFound;
}

#[oneof]
#[derive(PartialEq)]
pub enum Shape {
    Dot,
    Label(String),
    Circle { radius: f64 },
}

/// One of each kind of field, to send through the bindings and back.
#[record]
#[derive(PartialEq)]
pub struct Everything {
    pub flag: bool,
    pub unsigned: u64,
    pub signed: i64,
    pub ratio: f64,
    pub text: String,
    pub maybe: Option<String>,
    pub list: Vec<u32>,
    pub shapes: Vec<Shape>,
}

dispatch! {
    // answers with the number it was sent
    Ping(u32) -> Result<u32, TestError>;
    // the client's handler panics
    Boom() -> Result<(), TestError>;
    // the client's handler sleeps for this many milliseconds
    Slow(u64) -> Result<(), TestError>;
    // answers with the text it was sent
    Say(String) -> Result<String, TestError>;
}

#[record]
pub struct SayCall {
    pub tx: SayTx,
    pub text: String,
}

/// What happened to a dispatch the server sent.
#[oneof]
#[derive(PartialEq)]
pub enum Outcome {
    Answered,
    HandlerError,
    Internal,
    Unreachable,
}

#[record]
pub struct SlowCall {
    pub tx: SlowTx,
    pub millis: u64,
}

route! {
    Echo(String) -> Result<String, TestError>;
    EchoEverything(Everything) -> Result<Everything, TestError>;
    // always fails, with the id it was sent
    Lookup(u64) -> Result<(), LookupError>;
    Fail() -> Result<(), TestError>;
    Panic() -> Result<(), TestError>;
    Sleep(u64) -> Result<(), TestError>;
    Subscribe(PingTx) -> Result<(), TestError>;
    PingOnce(PingTx) -> Result<Outcome, TestError>;
    BoomOnce(BoomTx) -> Result<Outcome, TestError>;
    SlowOnce(SlowCall) -> Result<Outcome, TestError>;
    // answers straight away, then dispatches from a background task
    SlowLater(SlowCall) -> Result<(), TestError>;
    // dispatches twice at once, and says what happened to each
    SlowPair(SlowCall) -> Result<Vec<Outcome>, TestError>;
    // dispatches this text, and answers with what came back
    SayOnce(SayCall) -> Result<String, TestError>;
    // answers with how many bytes it was sent
    Length(String) -> Result<u64, TestError>;
    // answers with this many bytes
    Big(u32) -> Result<String, TestError>;
    // not in the server's router
    Missing() -> Result<(), TestError>;
}
