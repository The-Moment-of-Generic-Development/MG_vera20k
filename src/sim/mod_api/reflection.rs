//! Type-erased capability answers: the module API's one use of `Any`.
//!
//! A capability answers in one of two shapes: a plain number
//! (`crate::sim::mod_api::CallResult::Ok`) or a typed value the caller recovers
//! with [`ReflectValue::take`]. Reflection sits in its own module so the rest
//! of the SDK names neither `Any` nor `TypeId`: the registration table, the
//! lifecycle tables and every callee are concrete `fn` pointers.
//!
//! ## Read-only by construction
//! A [`ReflectValue`] hands out `&T` or `T`, never `&mut T`. A query
//! therefore cannot mutate what it read: ownership of the value stays with the
//! module that produced it, so the architecture guard on mutable handouts
//! needs no exemption for this file.
//!
//! ## Not a dispatch mechanism
//! Dispatch is by capability *name* into `crate::sim::mod_api::CallTable`.
//! `ReflectValue` only carries the answer back; a caller that receives the
//! wrong type gets [`ReflectError::WrongType`], never a different callee.

use std::any::{Any, TypeId};
use std::error::Error;
use std::fmt;

/// A type that may cross a capability boundary.
///
/// `TYPE_NAME` is a stable schema name for diagnostics and `list` output.
/// Matching is by `TypeId`, so two types may not share a name.
pub trait Reflected: Any {
    /// Stable schema name, e.g. `"miner.status"`.
    const TYPE_NAME: &'static str;
}

/// One erased answer of a [`Reflected`] type.
///
/// Deliberately not `Clone`: each value crosses the boundary once and is
/// consumed by [`ReflectValue::take`].
pub struct ReflectValue {
    type_id: TypeId,
    type_name: &'static str,
    value: Box<dyn Any>,
}

impl ReflectValue {
    /// Wrap one value of a [`Reflected`] type.
    pub fn of<T: Reflected>(value: T) -> Self {
        Self {
            type_id: TypeId::of::<T>(),
            type_name: T::TYPE_NAME,
            value: Box::new(value),
        }
    }

    /// The schema name the producer declared.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// The concrete type's id.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// Whether this value holds a `T`.
    pub fn is<T: Reflected>(&self) -> bool {
        self.type_id == TypeId::of::<T>()
    }

    /// Borrow the value as its concrete type.
    pub fn reflect<T: Reflected>(&self) -> Result<&T, ReflectError> {
        self.value
            .downcast_ref::<T>()
            .ok_or(ReflectError::WrongType {
                expected: T::TYPE_NAME,
                found: self.type_name,
            })
    }

    /// Recover the value by value.
    pub fn take<T: Reflected>(self) -> Result<T, ReflectError> {
        let found = self.type_name;
        self.value
            .downcast::<T>()
            .map(|value| *value)
            .map_err(|_| ReflectError::WrongType {
                expected: T::TYPE_NAME,
                found,
            })
    }
}

impl fmt::Debug for ReflectValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The payload is erased on purpose; the schema name identifies it.
        f.debug_tuple("ReflectValue")
            .field(&self.type_name)
            .finish()
    }
}

/// A caller asked for a type the value does not hold.
///
/// Unlike a failed lookup this is a programming error on the calling side: the
/// capability exists and answered, with a different schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReflectError {
    /// The value holds `found`, the caller asked for `expected`.
    WrongType {
        /// The `TYPE_NAME` the caller asked for.
        expected: &'static str,
        /// The `TYPE_NAME` the value actually holds.
        found: &'static str,
    },
}

impl fmt::Display for ReflectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType { expected, found } => {
                write!(
                    f,
                    "capability answered with {found}, caller asked for {expected}"
                )
            }
        }
    }
}

impl Error for ReflectError {}
