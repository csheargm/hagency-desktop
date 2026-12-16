use makepad_widgets::ScriptVm;

pub mod own_profile_watch;
pub mod user_profile;
pub mod user_profile_cache;
#[cfg(test)]
pub(crate) mod search_test_server;

// User names, room previews and avatars can arrive while a link pill is off screen.
thread_local! {
    static DISPLAY_CACHE_REVISION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn display_cache_revision() -> u64 {
    DISPLAY_CACHE_REVISION.with(std::cell::Cell::get)
}

pub(crate) fn invalidate_display_cache() {
    DISPLAY_CACHE_REVISION.with(|revision| revision.set(revision.get().wrapping_add(1)));
}

pub fn script_mod(vm: &mut ScriptVm) {
    user_profile::script_mod(vm);
}

pub mod user_verification_cache;
