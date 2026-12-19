//! The service URLs and app version, fixed at build time.
//! Runtime environment variables win, so a build can point at staging.

pub fn runtime_or(name: &str, built: &'static str) -> String {
    std::env::var(name).unwrap_or_else(|_| built.to_string())
}

fn non_empty(value: String, default: &str) -> String {
    if value.trim().is_empty() {
        default.to_string()
    } else {
        value
    }
}

/// Helix releases are built without the upstream Actions variables, so an
/// empty build value must still reach the public catalogue and auth service.
/// Self-hosters override either variable with their own URL.
pub fn api_url() -> String {
    non_empty(
        runtime_or("MAIN_VITE_API_URL", env!("HYDRA_BUILD_MAIN_VITE_API_URL")),
        "https://api.hydralauncher.gg",
    )
}

pub fn auth_url() -> String {
    non_empty(
        runtime_or("MAIN_VITE_AUTH_URL", env!("HYDRA_BUILD_MAIN_VITE_AUTH_URL")),
        "https://auth.hydralauncher.gg",
    )
}

pub fn checkout_url() -> String {
    runtime_or(
        "MAIN_VITE_CHECKOUT_URL",
        env!("HYDRA_BUILD_MAIN_VITE_CHECKOUT_URL"),
    )
}

pub fn app_version() -> &'static str {
    env!("HYDRA_APP_VERSION")
}

/// Staging when the API URL says so.
pub fn is_staging() -> bool {
    api_url().contains("staging")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_build_values_fall_back_to_the_public_services() {
        assert_eq!(non_empty(String::new(), "https://api"), "https://api");
        assert_eq!(non_empty("   ".into(), "https://api"), "https://api");
        assert_eq!(
            non_empty("https://self".into(), "https://api"),
            "https://self"
        );
    }

    #[test]
    fn the_catalogue_and_auth_urls_are_never_empty() {
        assert!(api_url().starts_with("http"), "api_url = {:?}", api_url());
        assert!(
            auth_url().starts_with("http"),
            "auth_url = {:?}",
            auth_url()
        );
    }
}
