//! Route ids: the same for the same definition, different for any change. See
//! the wiki's stability page.

use rstest::rstest;
use transit_core::route::RouteExt;

/// A module with one `GetUser` route in it.
macro_rules! protocol {
    ($name:ident, { $($user:tt)* }, $request:ty, { $($errors:tt)* }) => {
        #[allow(unused_imports)]
        mod $name {
            use transit_core::{error, record, route};

            error! { $($errors)* }

            #[record]
            pub struct User { $($user)* }

            route! { GetUser($request) -> Result<User, GetUserError>; }
        }
    };
}

protocol!(base, { pub id: u64, pub name: String }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(same, { pub id: u64, pub name: String }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(field_added, { pub id: u64, pub name: String, pub age: u8 }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(field_renamed, { pub id: u64, pub nick: String }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(field_retyped, { pub id: u32, pub name: String }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(fields_reordered, { pub name: String, pub id: u64 }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(request_changed, { pub id: u64, pub name: String }, u32, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound;
});
protocol!(shard_added, { pub id: u64, pub name: String }, u64, {
    NotFound("nope"); Denied("denied"); GetUserError = NotFound | Denied;
});

mod renamed {
    use transit_core::route;

    pub use super::base::{GetUserError, User};

    route! { FetchUser(u64) -> Result<User, GetUserError>; }
}

#[test]
fn the_same_definition_has_the_same_id() {
    assert_eq!(base::GetUser::ID, same::GetUser::ID);
}

#[rstest]
#[case::field_added(field_added::GetUser::ID)]
#[case::field_renamed(field_renamed::GetUser::ID)]
#[case::field_retyped(field_retyped::GetUser::ID)]
#[case::fields_reordered(fields_reordered::GetUser::ID)]
#[case::request_changed(request_changed::GetUser::ID)]
#[case::shard_added(shard_added::GetUser::ID)]
#[case::route_renamed(renamed::FetchUser::ID)]
fn a_changed_definition_has_a_different_id(#[case] changed: u64) {
    assert_ne!(base::GetUser::ID, changed);
}
