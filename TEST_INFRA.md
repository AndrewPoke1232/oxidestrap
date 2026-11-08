# E2E Test Infra: OxideStrap

## Test Philosophy
- Opaque-box and requirement-driven testing.
- Methodology: Category-Partition + Boundary Value Analysis + Pairwise Combinatorial + Real-World Workload Testing.

## Feature Inventory Coverage
| # | Feature | Source | Tier 1 | Tier 2 | Tier 3 |
|---|---------|--------|:------:|:------:|:------:|
| 1 | Vulkan Rendering Persistence | ORIGINAL_REQUEST §R1 | 5 | 5 | ✓ |
| 2 | FPS 0 vs Uncapped (2147483647) | ORIGINAL_REQUEST §R2 | 5 | 5 | ✓ |
| 3 | Full-Duration Minecraft Sound | ORIGINAL_REQUEST §R3 | 5 | 5 | ✓ |
| 4 | Online FastFlag Catalog & Caching | ORIGINAL_REQUEST §R4 | 5 | 5 | ✓ |
| 5 | Deep Link Rejoin | ORIGINAL_REQUEST §R5 | 5 | 5 | ✓ |
| 6 | Dashboard UI Wrap & Button Layout | ORIGINAL_REQUEST §R6 | 5 | 5 | ✓ |

## Test Architecture
- Test runner: `cargo test --test e2e_suite` / `cargo test`
- Harness: Integration tests in `tests/e2e_suite.rs` or `tests/` exercising public API and serialized artifacts.
- Pass/Fail semantics: Exit code 0, all assertions pass.

## Real-World Application Scenarios (Tier 4)
| # | Scenario | Features Exercised | Complexity |
|---|----------|--------------------|------------|
| 1 | Fresh install and configure Vulkan + 0 FPS target -> launch -> verify ClientAppSettings.json | F1, F2 | Medium |
| 2 | Switch framerate to Uncapped -> verify DFIntTaskSchedulerTargetFps == 2147483647 | F2 | Low |
| 3 | Sound theme deployment with Minecraft sound -> verify byte length > 5296 and valid Vorbis stream | F3 | Medium |
| 4 | FastFlag search against online catalog -> verify flag count > 20,000 and cache file write | F4 | High |
| 5 | Server rejoin simulation -> verify launch arguments contain exact deep link with placeId & gameInstanceId | F5 | Medium |

## Coverage Thresholds
- Tier 1: >= 5 per feature (30 tests)
- Tier 2: >= 5 per feature (30 tests)
- Tier 3: Pairwise coverage across features
- Tier 4: >= 5 realistic application scenarios
