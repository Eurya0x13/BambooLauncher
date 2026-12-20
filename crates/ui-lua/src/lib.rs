#![cfg(not(target_os = "android"))]

use bamboo_design::design_system;
mod lua_ui;

pub use lua_ui::run;
