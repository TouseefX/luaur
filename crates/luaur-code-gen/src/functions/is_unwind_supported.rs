use crate::macros::codegen_target_a_64::CODEGEN_TARGET_A64;
use crate::macros::codegen_target_x_64::CODEGEN_TARGET_X64;

pub fn is_unwind_supported() -> bool {
    #[cfg(all(
        target_os = "windows",
        any(target_arch = "x86_64", target_arch = "x86")
    ))]
    {
        true
    }

    #[cfg(all(
        target_os = "macos",
        target_arch = "aarch64",
        not(target_os = "windows")
    ))]
    {
        // libunwind on macOS 12 and earlier (which maps to osrelease 21) assumes JIT
        // frames use pointer authentication without a way to override that.
        // Check kern.osrelease >= 22.
        use std::process::Command;

        let output = Command::new("sysctl")
            .arg("-n")
            .arg("kern.osrelease")
            .output();

        match output {
            Ok(out) if out.status.success() => {
                let ver = String::from_utf8_lossy(&out.stdout);
                let ver = ver.trim();
                matches!(ver.parse::<u32>(), Ok(n) if n >= 22)
            }
            _ => false,
        }
    }

    #[cfg(all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64"),
        not(target_os = "windows"),
        not(all(target_os = "macos", target_arch = "aarch64"))
    ))]
    {
        true
    }

    #[cfg(not(any(
        all(
            target_os = "windows",
            any(target_arch = "x86_64", target_arch = "x86")
        ),
        all(target_os = "macos", target_arch = "aarch64"),
        all(
            any(target_os = "linux", target_os = "macos"),
            any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64"),
            not(all(target_os = "macos", target_arch = "aarch64"))
        )
    )))]
    {
        false
    }
}

// Android intentionally remains unsupported until the JIT's frame registration
// is verified against the *same* unwinder used by Rust panics in an actual APK.
// Compiling the registration code alone does not establish that guarantee.
#[cfg(all(test, target_os = "android"))]
mod android_tests {
    #[test]
    fn android_jit_fails_closed_until_unwind_is_verified() {
        assert!(!super::is_unwind_supported());
    }
}
