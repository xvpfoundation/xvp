//! XVP on Android: the decoders, surfaces and sound devices of the system for the shared
//! player and renderer, the threads that they run on, and the border to Kotlin.
//!
//! The parts that touch neither the system nor the virtual machine compile everywhere, so
//! that their tests run on every computer.
#![cfg_attr(
    not(target_os = "android"),
    allow(dead_code, unused_imports, reason = "only Android runs all of it")
)]

#[cfg(not(target_os = "android"))]
use xvp_sound as _;

mod bell;
mod canvas;
mod choice;
mod download;
mod engine;
mod equalizer;
mod ffmpeg;
mod landing;
mod list;
mod memory;
mod names;
mod samples;
mod sketch;
mod track;
mod veil;
mod vote;
mod wire;
mod worker;

#[cfg(target_os = "android")]
mod catalog;
#[cfg(target_os = "android")]
mod display;
#[cfg(target_os = "android")]
mod exports;
#[cfg(target_os = "android")]
mod files;
#[cfg(target_os = "android")]
mod glance;
#[cfg(target_os = "android")]
mod host;
#[cfg(target_os = "android")]
mod jni;
#[cfg(target_os = "android")]
mod log;
#[cfg(target_os = "android")]
mod machine;
#[cfg(target_os = "android")]
mod ndk;
#[cfg(target_os = "android")]
mod picture;
#[cfg(target_os = "android")]
mod sound;
#[cfg(target_os = "android")]
mod stage;
#[cfg(target_os = "android")]
mod window;
