//! Native entry points for the Android editor.

#![warn(missing_docs)]

#[cfg(any(target_os = "android", test))]
mod editor;

#[cfg(target_os = "android")]
mod android;
