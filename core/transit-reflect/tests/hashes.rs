//! What makes two types hash the same, with either kind of hashing.
//!
//! These run with the default `stable` hashing. For the other one:
//! `cargo nextest run -p transit-reflect --features unstable`.

use std::collections::{BTreeMap, HashMap, VecDeque};

use rstest::rstest;
use transit_reflect::{TypeHash, route_id};

fn all_different(hashes: &[(&str, u64)]) {
    for (i, (a, hash_a)) in hashes.iter().enumerate() {
        for (b, hash_b) in &hashes[i + 1..] {
            assert_ne!(hash_a, hash_b, "{a} and {b} have the same hash");
        }
    }
}

macro_rules! hashes {
    ($($ty:ty),* $(,)?) => {
        &[$((stringify!($ty), <$ty as TypeHash>::HASH)),*]
    };
}

#[test]
fn builtin_types_are_all_different() {
    all_different(hashes![
        bool, char, String,
        u8, u16, u32, u64, u128, usize,
        i8, i16, i32, i64, i128, isize,
        f32, f64,
        (), (u8,), (u8, u16), (u16, u8), (u8, u8), ((u8, u8), u8), (u8, (u8, u8)),
        [u8; 1], [u8; 2], [u16; 1],
        Option<u8>, Option<u16>, Option<Option<u8>>,
        Vec<u8>, Vec<u16>, Vec<Vec<u8>>, Option<Vec<u8>>, Vec<Option<u8>>,
        VecDeque<u8>,
        Result<u8, u16>, Result<u16, u8>,
        HashMap<u8, u16>, HashMap<u16, u8>, BTreeMap<u8, u16>,
    ]);
}

/// The same struct and enum, with one thing changed in each module.
macro_rules! shape {
    ($name:ident, $ty:ident { $($fields:tt)* }, { $($variants:tt)* }) => {
        #[allow(dead_code)]
        mod $name {
            #[cfg_attr(not(feature = "unstable"), derive(type_signature::TypeSignature))]
            pub struct $ty { $($fields)* }

            #[cfg_attr(not(feature = "unstable"), derive(type_signature::TypeSignature))]
            pub enum Choice { $($variants)* }

            pub type Struct = $ty;
        }
    };
}

shape!(base, Point { x: u32, y: u32 }, { A, B(u8), C { n: u8 } });
shape!(same, Point { x: u32, y: u32 }, { A, B(u8), C { n: u8 } });
shape!(renamed_member, Point { x: u32, z: u32 }, { A, B(u8), C { m: u8 } });
shape!(reordered, Point { y: u32, x: u32 }, { B(u8), A, C { n: u8 } });
shape!(retyped, Point { x: u32, y: u64 }, { A, B(u16), C { n: u8 } });
shape!(added, Point { x: u32, y: u32, z: u32 }, { A, B(u8), C { n: u8 }, D });
shape!(removed, Point { x: u32 }, { A, B(u8) });
shape!(renamed_variant, Point { x: u32, y: u32 }, { Z, B(u8), C { n: u8 } });
shape!(renamed_type, Spot { x: u32, y: u32 }, { A, B(u8), C { n: u8 } });

#[test]
fn the_same_definition_hashes_the_same() {
    assert_eq!(base::Struct::HASH, same::Struct::HASH);
    assert_eq!(base::Choice::HASH, same::Choice::HASH);
}

#[rstest]
#[case::renamed_member(renamed_member::Struct::HASH, renamed_member::Choice::HASH)]
#[case::reordered(reordered::Struct::HASH, reordered::Choice::HASH)]
#[case::retyped(retyped::Struct::HASH, retyped::Choice::HASH)]
#[case::added(added::Struct::HASH, added::Choice::HASH)]
#[case::removed(removed::Struct::HASH, removed::Choice::HASH)]
fn a_changed_definition_hashes_differently(#[case] a_struct: u64, #[case] an_enum: u64) {
    assert_ne!(base::Struct::HASH, a_struct);
    assert_ne!(base::Choice::HASH, an_enum);
}

#[test]
fn a_renamed_variant_hashes_differently() {
    assert_ne!(base::Choice::HASH, renamed_variant::Choice::HASH);
}

#[test]
fn only_unstable_hashing_ignores_a_types_name() {
    let same = base::Struct::HASH == renamed_type::Struct::HASH;
    assert_eq!(same, cfg!(feature = "unstable"));
}

#[test]
fn a_change_deep_inside_reaches_the_outside() {
    assert_ne!(
        <Vec<Option<base::Struct>>>::HASH,
        <Vec<Option<retyped::Struct>>>::HASH
    );
}

#[test]
fn a_route_id_depends_on_its_name_and_both_types() {
    all_different(&[
        ("base", route_id::<u8, u16>("Route")),
        ("another name", route_id::<u8, u16>("Other")),
        ("another request", route_id::<u32, u16>("Route")),
        ("another response", route_id::<u8, u32>("Route")),
        ("swapped", route_id::<u16, u8>("Route")),
    ]);
}

/// Types only the compiler's reflection can hash.
#[cfg(feature = "unstable")]
#[test]
fn unstable_hashing_takes_types_with_no_derive() {
    union Bits {
        _int: u32,
        _float: f32,
    }

    all_different(hashes![
        Bits,
        &'static str,
        &'static [u8],
        &'static mut [u8],
        *const u8,
        *mut u8,
        &'static u8,
        fn(u8) -> u16,
        fn(u16) -> u8,
        fn(u8),
        fn(),
        std::time::Duration,
        std::net::Ipv4Addr,
        std::net::Ipv6Addr,
        std::num::NonZeroU8,
        std::sync::atomic::AtomicU8,
        u8,
        Box<u8>,
        std::rc::Rc<u8>,
        std::sync::Arc<u8>,
        std::marker::PhantomData<u8>,
        std::marker::PhantomData<u16>,
    ]);
}
