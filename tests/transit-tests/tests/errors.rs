//! `error!`, and the macros that turn other errors into protocol errors.

use std::io;

use snafu::ResultExt;
use transit_core::{
    InternalError, InternalErrorContext, InternalSnafu, TransitErrorContext, error,
};

error! {
    NotFound("no user {id}") { id: u64 };
    Denied("denied");

    GetUserError = NotFound | Denied;
}

fn io_error() -> Result<(), io::Error> {
    Err(io::Error::other("disk on fire"))
}

fn message(error: &GetUserError) -> &str {
    match error {
        GetUserError::InternalError { source } => &source.message,
        other => panic!("expected an internal error, got {other:?}"),
    }
}

#[test]
fn shards_and_composed_errors_display_their_message() {
    assert_eq!(NotFound { id: 4 }.to_string(), "no user 4");
    assert_eq!(
        GetUserError::from(NotFound { id: 4 }).to_string(),
        "no user 4"
    );
    assert_eq!(GetUserError::from(Denied).to_string(), "denied");
}

#[test]
fn question_mark_turns_a_shard_into_the_composed_error() {
    fn find() -> Result<(), GetUserError> {
        Err(NotFound { id: 4 })?
    }

    assert!(matches!(
        find(),
        Err(GetUserError::NotFound {
            source: NotFound { id: 4 }
        })
    ));
}

#[test]
fn transit_error_context_swaps_the_error() {
    fn find(id: u64) -> Result<(), GetUserError> {
        io_error().context(TransitErrorContext!(NotFound { id }))?;
        Ok(())
    }

    assert!(matches!(
        find(4),
        Err(GetUserError::NotFound {
            source: NotFound { id: 4 }
        })
    ));
}

#[test]
fn transit_error_context_takes_display_only_errors() {
    fn find() -> Result<(), GetUserError> {
        Err::<(), _>("not an Error").context(TransitErrorContext!(via(display), Denied))?;
        Ok(())
    }

    assert!(matches!(find(), Err(GetUserError::Denied { .. })));
}

#[test]
fn internal_snafu_keeps_the_sources_message() {
    fn find() -> Result<(), GetUserError> {
        io_error().context(InternalSnafu)?;
        Ok(())
    }

    assert_eq!(message(&find().unwrap_err()), "disk on fire");
}

#[test]
fn internal_error_context_hides_the_sources_message() {
    fn find(id: u64) -> Result<(), GetUserError> {
        io_error().context(InternalErrorContext!("couldn't load user {}", id))?;
        Ok(())
    }

    assert_eq!(message(&find(4).unwrap_err()), "couldn't load user 4");
}

#[test]
fn internal_error_builds_one_from_nothing() {
    let error: GetUserError = InternalError!(ctx(none), "user {} is cursed", 4).into();
    assert_eq!(message(&error), "user 4 is cursed");

    let source = io_error().unwrap_err();
    let error: GetUserError = InternalError!(ctx(source), "no luck").into();
    assert_eq!(message(&error), "no luck");
}

#[test]
fn whatever_becomes_an_internal_error() {
    fn find() -> Result<(), GetUserError> {
        snafu::whatever!("shrug {}", 4)
    }

    assert_eq!(message(&find().unwrap_err()), "shrug 4");
}
