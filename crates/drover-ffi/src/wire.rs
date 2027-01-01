use std::fmt;

use serde_json::Value;

use crate::error::{FfiError, local};

/// A value that crosses to Swift as JSON: a record is an array of its fields in order, a plain case its name.
pub trait Wire: Sized {
    #[cfg(feature = "bindgen")]
    const SHAPE: &'static Shape;

    fn put(&self, out: &mut Vec<u8>);

    fn take(sent: Value) -> Result<Self, Refused>;
}

/// JSON that does not hold the expected value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(String);

impl Refused {
    pub(crate) fn new(why: impl fmt::Display) -> Self {
        Self(why.to_string())
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

impl From<Refused> for FfiError {
    fn from(why: Refused) -> Self {
        local(why.0)
    }
}

/// The Swift side of a [`Wire`] type.
#[cfg(feature = "bindgen")]
#[derive(Debug)]
pub enum Shape {
    Plain(&'static str),
    List(&'static Self),
    Maybe(&'static Self),
    Record {
        name: &'static str,
        fields: &'static [Part],
    },
    Names {
        name: &'static str,
        cases: &'static [&'static str],
    },
    Choice {
        name: &'static str,
        cases: &'static [(&'static str, &'static [Part])],
    },
}

/// One field of a record or case; the name is empty when Swift shows none.
#[cfg(feature = "bindgen")]
#[derive(Debug)]
pub struct Part {
    pub name: &'static str,
    pub shape: &'static Shape,
    pub default: Option<&'static str>,
}

/// One function that Swift reaches by name.
#[cfg(feature = "bindgen")]
#[derive(Debug, Clone, Copy)]
pub struct Call {
    pub name: &'static str,
    pub takes: &'static [Part],
    pub gives: &'static Shape,
}

/// The JSON of `value`.
pub fn send(value: &impl Wire) -> Vec<u8> {
    let mut out = Vec::new();
    value.put(&mut out);
    out
}

/// Reads the value that [`send`] wrote, or that Swift answered.
pub fn receive<T: Wire>(sent: &[u8]) -> Result<T, Refused> {
    T::take(serde_json::from_slice(sent).map_err(Refused::new)?)
}

pub(crate) struct Row<'a>(&'a mut Vec<u8>);

impl<'a> Row<'a> {
    pub(crate) fn open(out: &'a mut Vec<u8>) -> Self {
        out.push(b'[');
        Self(out)
    }

    pub(crate) fn item(&mut self, value: &impl Wire) {
        value.put(self.0);
        self.0.push(b',');
    }

    pub(crate) fn name(&mut self, name: &str) {
        text(name, self.0);
        self.0.push(b',');
    }

    pub(crate) fn close(self) {
        if self.0.ends_with(b",") {
            self.0.pop();
        }
        self.0.push(b']');
    }
}

pub(crate) struct Cells {
    of: &'static str,
    left: std::vec::IntoIter<Value>,
}

impl Cells {
    pub(crate) fn of(of: &'static str, sent: Value) -> Result<Self, Refused> {
        let Value::Array(cells) = sent else {
            return Err(Refused(format!("{of} is not a list")));
        };
        let left = cells.into_iter();
        Ok(Self { of, left })
    }

    pub(crate) fn read(sent: &[u8]) -> Result<Self, Refused> {
        Self::of("call", serde_json::from_slice(sent).map_err(Refused::new)?)
    }

    pub(crate) fn next<T: Wire>(&mut self) -> Result<T, Refused> {
        let of = self.of;
        let cell = self.left.next().ok_or_else(|| Refused(format!("{of} is too short")))?;
        T::take(cell).map_err(|why| Refused(format!("{of}: {why}")))
    }
}

pub(crate) fn text(text: &str, out: &mut Vec<u8>) {
    serde_json::to_writer(out, text).ok();
}

pub(crate) fn unknown<T>(of: &str, name: &str) -> Result<T, Refused> {
    Err(Refused(format!("{of} has no case {name}")))
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;

macro_rules! plain {
    ($($kind:ident $swift:literal)+) => {$(
        impl Wire for $kind {
            #[cfg(feature = "bindgen")]
            const SHAPE: &'static Shape = &Shape::Plain($swift);

            fn put(&self, out: &mut Vec<u8>) {
                serde_json::to_writer(out, self).ok();
            }

            fn take(sent: Value) -> Result<Self, Refused> {
                serde_json::from_value(sent).map_err(Refused::new)
            }
        }
    )+};
}

plain! { bool "Bool" u8 "UInt8" u16 "UInt16" u32 "UInt32" u64 "UInt64" i16 "Int16" i32 "Int32" i64 "Int64" String "String" }

macro_rules! float {
    ($($kind:ident $swift:literal)+) => {$(
        impl Wire for $kind {
            #[cfg(feature = "bindgen")]
            const SHAPE: &'static Shape = &Shape::Plain($swift);

            fn put(&self, out: &mut Vec<u8>) {
                if self.is_finite() {
                    serde_json::to_writer(out, self).ok();
                } else {
                    text(&self.to_string(), out);
                }
            }

            fn take(sent: Value) -> Result<Self, Refused> {
                let digits = match sent {
                    Value::String(name) => name,
                    number => number.to_string(),
                };
                digits.parse().map_err(Refused::new)
            }
        }
    )+};
}

float! { f32 "Float" f64 "Double" }

impl Wire for () {
    #[cfg(feature = "bindgen")]
    const SHAPE: &'static Shape = &Shape::Plain("Nothing");

    fn put(&self, out: &mut Vec<u8>) {
        out.extend(b"null");
    }

    fn take(sent: Value) -> Result<Self, Refused> {
        serde_json::from_value(sent).map_err(Refused::new)
    }
}

impl<T: Wire> Wire for Vec<T> {
    #[cfg(feature = "bindgen")]
    const SHAPE: &'static Shape = &Shape::List(T::SHAPE);

    fn put(&self, out: &mut Vec<u8>) {
        let mut row = Row::open(out);
        for item in self {
            row.item(item);
        }
        row.close();
    }

    fn take(sent: Value) -> Result<Self, Refused> {
        let Value::Array(items) = sent else {
            return Err(Refused("not a list".to_owned()));
        };
        items.into_iter().map(T::take).collect()
    }
}

impl<T: Wire> Wire for Option<T> {
    #[cfg(feature = "bindgen")]
    const SHAPE: &'static Shape = &Shape::Maybe(T::SHAPE);

    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Some(value) => value.put(out),
            None => out.extend(b"null"),
        }
    }

    fn take(sent: Value) -> Result<Self, Refused> {
        (!sent.is_null()).then(|| T::take(sent)).transpose()
    }
}

macro_rules! wire_record {
    ($name:ident { $( $f:ident : $ty:ty $(| $default:tt)? ),+ }) => {
        impl $crate::wire::Wire for $name {
            #[cfg(feature = "bindgen")]
            const SHAPE: &'static $crate::wire::Shape = &$crate::wire::Shape::Record {
                name: stringify!($name),
                fields: &[$( wire_part!(stringify!($f), $ty $(, $default)?) ),+],
            };

            fn put(&self, out: &mut Vec<u8>) {
                let Self { $($f),+ } = self;
                let mut row = $crate::wire::Row::open(out);
                $( row.item($f); )+
                row.close();
            }

            fn take(sent: serde_json::Value) -> Result<Self, $crate::wire::Refused> {
                let mut row = $crate::wire::Cells::of(stringify!($name), sent)?;
                Ok(Self { $( $f: row.next::<$ty>()? ),+ })
            }
        }
    };
}

#[cfg(feature = "bindgen")]
macro_rules! wire_part {
    (@default) => { None };
    (@default $default:tt) => { Some(stringify!($default)) };
    ($name:expr, $ty:ty $(, $default:tt)?) => {
        $crate::wire::Part {
            name: $name,
            shape: <$ty as $crate::wire::Wire>::SHAPE,
            default: wire_part!(@default $($default)?),
        }
    };
}

macro_rules! wire_enum {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        impl $crate::wire::Wire for $name {
            #[cfg(feature = "bindgen")]
            const SHAPE: &'static $crate::wire::Shape = &$crate::wire::Shape::Names {
                name: stringify!($name),
                cases: &[$(stringify!($variant)),+],
            };

            fn put(&self, out: &mut Vec<u8>) {
                let name = match self { $(Self::$variant => stringify!($variant)),+ };
                $crate::wire::text(name, out);
            }

            fn take(sent: serde_json::Value) -> Result<Self, $crate::wire::Refused> {
                match <String as $crate::wire::Wire>::take(sent)?.as_str() {
                    $(stringify!($variant) => Ok(Self::$variant),)+
                    name => $crate::wire::unknown(stringify!($name), name),
                }
            }
        }
    };
    ($name:ident { $(
        $variant:ident $({ $($part:ident : $ty:ty),+ $(,)? })? $(( $only:ident : $inner:ty ))?
    ),+ $(,)? }) => {
        impl $crate::wire::Wire for $name {
            #[cfg(feature = "bindgen")]
            const SHAPE: &'static $crate::wire::Shape = &$crate::wire::Shape::Choice {
                name: stringify!($name),
                cases: &[$( (stringify!($variant), &[
                    $( $( wire_part!(stringify!($part), $ty) ),+ )?
                    $( wire_part!("", $inner) )?
                ]) ),+],
            };

            fn put(&self, out: &mut Vec<u8>) {
                let mut row = $crate::wire::Row::open(out);
                match self { $(
                    Self::$variant $({ $($part),+ })? $(($only))? => {
                        row.name(stringify!($variant));
                        $( $( row.item($part); )+ )?
                        $( row.item($only); )?
                    }
                )+ }
                row.close();
            }

            fn take(sent: serde_json::Value) -> Result<Self, $crate::wire::Refused> {
                let mut row = $crate::wire::Cells::of(stringify!($name), sent)?;
                match row.next::<String>()?.as_str() {
                    $(stringify!($variant) => Ok(Self::$variant
                        $({ $($part: row.next::<$ty>()?),+ })?
                        $(( row.next::<$inner>()? ))?
                    ),)+
                    name => $crate::wire::unknown(stringify!($name), name),
                }
            }
        }
    };
}
