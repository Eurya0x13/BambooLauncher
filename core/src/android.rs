pub use bamboo_platform::android::*;

pub fn game_result(id: i64, code: i32) {
    crate::minecraft::launch::android_game_result(id, code);
}
