//! CPU Feature Detection and Portable Vectorization Utilities
//!
//! Provides safe runtime hardware feature queries and dynamic routine dispatch
//! using `std::is_x86_feature_detected!`.
//!
//! Build-time `-C target-cpu=native` is strictly avoided across the workspace
//! to guarantee zero STATUS_ILLEGAL_INSTRUCTION (0xC000001D) crashes on user
//! machines lacking modern instruction sets (Pentium, Celeron, legacy Core/AMD, VMs).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuFeatures {
    pub sse2: bool,
    pub sse41: bool,
    pub sse42: bool,
    pub avx: bool,
    pub avx2: bool,
    pub bmi1: bool,
    pub bmi2: bool,
    pub fma: bool,
}

impl CpuFeatures {
    /// Detects host CPU hardware features dynamically at runtime
    pub fn detect() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            Self {
                sse2: is_x86_feature_detected!("sse2"),
                sse41: is_x86_feature_detected!("sse4.1"),
                sse42: is_x86_feature_detected!("sse4.2"),
                avx: is_x86_feature_detected!("avx"),
                avx2: is_x86_feature_detected!("avx2"),
                bmi1: is_x86_feature_detected!("bmi1"),
                bmi2: is_x86_feature_detected!("bmi2"),
                fma: is_x86_feature_detected!("fma"),
            }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            Self {
                sse2: false,
                sse41: false,
                sse42: false,
                avx: false,
                avx2: false,
                bmi1: false,
                bmi2: false,
                fma: false,
            }
        }
    }

    /// Formats hardware capability summary string for diagnostic logs or UI display
    pub fn summary(&self) -> String {
        format!(
            "arch={}, SSE2={}, AVX={}, AVX2={}, BMI2={}",
            std::env::consts::ARCH,
            self.sse2,
            self.avx,
            self.avx2,
            self.bmi2,
        )
    }
}

/// Dynamic case-insensitive ASCII substring search with runtime CPU feature dispatch.
/// Uses runtime detection rather than build-time target features to maintain 100% CPU compatibility.
pub fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if is_x86_feature_detected!("avx2") {
            return unsafe { contains_avx2_dispatch(haystack.as_bytes(), needle.as_bytes()) };
        }
    }

    // Universal portable fallback for any x86/x86_64/ARM CPU
    portable_contains_ignore_ascii_case(haystack.as_bytes(), needle.as_bytes())
}

/// Dynamic prefix matching with universal portable baseline
pub fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    if prefix.len() > haystack.len() {
        return false;
    }
    let haystack_bytes = &haystack.as_bytes()[..prefix.len()];
    let prefix_bytes = prefix.as_bytes();
    haystack_bytes
        .iter()
        .zip(prefix_bytes.iter())
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

#[inline]
pub fn portable_contains_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
pub unsafe fn contains_avx2_dispatch(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    let first = needle[0].to_ascii_lowercase();
    let needle_len = needle.len();
    if needle_len == 1 {
        for &b in haystack {
            if b.to_ascii_lowercase() == first {
                return true;
            }
        }
        return false;
    }

    for i in 0..=(haystack.len() - needle_len) {
        if haystack[i].to_ascii_lowercase() == first {
            let mut matches = true;
            for j in 1..needle_len {
                if !haystack[i + j].eq_ignore_ascii_case(&needle[j]) {
                    matches = false;
                    break;
                }
            }
            if matches {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cpu_features_detect_baseline() {
        let features = CpuFeatures::detect();
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            assert!(features.sse2, "SSE2 baseline must be supported on x86/x86_64");
        }
        let summary = features.summary();
        assert!(summary.contains("arch="));
    }

    #[test]
    fn test_runtime_dispatched_contains_ignore_ascii_case() {
        assert!(contains_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "scheduler"));
        assert!(contains_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "FPS"));
        assert!(contains_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "dfint"));
        assert!(!contains_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "Vulkan"));
        assert!(contains_ignore_ascii_case("Hello World", ""));
        assert!(!contains_ignore_ascii_case("Short", "VeryLongNeedleString"));
    }

    #[test]
    fn test_runtime_and_portable_equivalence() {
        let test_cases = [
            ("The Quick Brown Fox Jumps Over The Lazy Dog", "fox"),
            ("The Quick Brown Fox Jumps Over The Lazy Dog", "FOX"),
            ("The Quick Brown Fox Jumps Over The Lazy Dog", "cat"),
            ("FFlagDebugGraphicsPreferVulkan", "vulkan"),
            ("FFlagDebugGraphicsPreferVulkan", "GRAPHICS"),
            ("ExactMatch", "ExactMatch"),
            ("a", "A"),
            ("a", "b"),
            ("", ""),
        ];

        for (h, n) in test_cases {
            let portable = portable_contains_ignore_ascii_case(h.as_bytes(), n.as_bytes());
            let runtime = contains_ignore_ascii_case(h, n);
            assert_eq!(
                portable, runtime,
                "Portable and runtime dispatched results must match for h='{}', n='{}'",
                h, n
            );
        }
    }

    #[test]
    fn test_starts_with_ignore_ascii_case() {
        assert!(starts_with_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "dfint"));
        assert!(starts_with_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "DFINT"));
        assert!(!starts_with_ignore_ascii_case("DFIntTaskSchedulerTargetFps", "FFlag"));
    }
}
