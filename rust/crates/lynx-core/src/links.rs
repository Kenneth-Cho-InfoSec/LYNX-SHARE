//! LYNX SHARE's outside addresses that the app opens in the browser: one constant per address, so
//! every menu item, window and button that opens it follows. Port of `core/Links.h`.

// The donation page (round 190fq): Help › Support LYNX SHARE..., the About window and the
// start-up note open it. Donating is optional and never unlocks anything.
pub const DONATE: &str = "https://ko-fi.com/lynxshare";

#[cfg(test)]
mod tests {
    use super::*;

    // donate190fq_one_donation_url_everywhere (the URL's shape; the app's uses are its own slice)
    #[test]
    fn one_donation_url() {
        let url = DONATE;
        assert!(url.starts_with("https://ko-fi.com/"));
        let name = &url["https://ko-fi.com/".len()..];
        assert!(!name.is_empty() && !name.contains('/'));
    }
}
