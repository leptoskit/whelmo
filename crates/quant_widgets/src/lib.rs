//! What whelmo's widgets show: on a Mac's desktop from [`desktop`], and on a
//! phone's home screen from [`phone`].
//!
//! The system draws a widget from its last picture, usually with whelmo not
//! running, and limits how often it draws a new one. So a picture says
//! nothing that goes wrong by itself, such as "3 minutes ago", and each one
//! carries the hour from which it owns up to being old.

#[cfg(feature = "desktop")]
pub mod desktop;
pub mod paint;
#[cfg(any(feature = "desktop", feature = "phone"))]
mod parts;
#[cfg(feature = "phone")]
pub mod phone;
