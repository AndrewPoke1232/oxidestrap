fn main() {
    #[cfg(windows)]
    {
        let mut rc_path = None;

        // 1. Check if rc.exe is directly runnable from PATH
        if let Ok(output) = std::process::Command::new("where.exe").arg("rc.exe").output() {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if let Some(first_line) = stdout.lines().next() {
                    let candidate = std::path::PathBuf::from(first_line.trim());
                    if candidate.is_file() {
                        rc_path = Some(candidate);
                    }
                }
            }
        }

        // 2. Scan Windows Kits directories dynamically for any installed SDK version
        if rc_path.is_none() {
            let base_roots = [
                r"C:\Program Files (x86)\Windows Kits\10\bin",
                r"C:\Program Files\Windows Kits\10\bin",
                r"C:\Program Files (x86)\Windows Kits\8.1\bin",
            ];

            let mut candidates = Vec::new();
            for base in &base_roots {
                let base_path = std::path::Path::new(base);
                if let Ok(entries) = std::fs::read_dir(base_path) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_dir() {
                            for arch in &["x64", "x86", "arm64"] {
                                let c = path.join(arch).join("rc.exe");
                                if c.is_file() {
                                    candidates.push(c);
                                }
                            }
                        }
                    }
                }
            }
            candidates.sort_by(|a, b| b.cmp(a));
            if let Some(c) = candidates.into_iter().next() {
                rc_path = Some(c);
            }
        }

        // 3. Fallback well-known static paths
        if rc_path.is_none() {
            let win_kits_dirs = [
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe",
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64\rc.exe",
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.22000.0\x64\rc.exe",
                r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.19041.0\x64\rc.exe",
                r"C:\Program Files (x86)\Windows Kits\10\bin\x64\rc.exe",
            ];
            for path_str in &win_kits_dirs {
                let candidate = std::path::PathBuf::from(path_str);
                if candidate.is_file() {
                    rc_path = Some(candidate);
                    break;
                }
            }
        }

        let out_dir = std::env::var("OUT_DIR").unwrap();
        let rc_file = std::path::Path::new(&out_dir).join("oxidestrap.rc");
        let res_file = std::path::Path::new(&out_dir).join("oxidestrap.res");

        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let icon_path = std::path::Path::new(&manifest_dir).join("assets").join("icon.ico");
        let manifest_path = std::path::Path::new(&manifest_dir).join("assets").join("OxideStrap.manifest");

        let rc_content = format!(
            r#"#pragma code_page(65001)
1 VERSIONINFO
FILEVERSION 0,4,0,0
PRODUCTVERSION 0,4,0,0
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "OxideStrap"
            VALUE "FileDescription", "OxideStrap Roblox Bootstrapper & Launcher (v0.4.0 Early Testing)"
            VALUE "FileVersion", "0.4.0.0"
            VALUE "InternalName", "OxideStrap.exe"
            VALUE "LegalCopyright", "Copyright (C) 2026 OxideStrap Contributors"
            VALUE "OriginalFilename", "OxideStrap.exe"
            VALUE "ProductName", "OxideStrap"
            VALUE "ProductVersion", "0.4.0.0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END

1 ICON "{}"
1 24 "{}"
"#,
            icon_path.to_str().unwrap().replace('\\', "/"),
            manifest_path.to_str().unwrap().replace('\\', "/")
        );

        std::fs::write(&rc_file, rc_content).unwrap();

        let rc_exe = rc_path.unwrap_or_else(|| std::path::PathBuf::from("rc.exe"));
        let status = std::process::Command::new(&rc_exe)
            .arg(format!("/I{}", manifest_dir))
            .arg(format!("/fo{}", res_file.display()))
            .arg(&rc_file)
            .status()
            .expect("Failed to execute rc.exe");

        if status.success() {
            println!("cargo:rustc-link-arg={}", res_file.display());
            println!("cargo:rerun-if-changed=build.rs");
            println!("cargo:rerun-if-changed=assets/icon.ico");
            println!("cargo:rerun-if-changed=assets/OxideStrap.manifest");
        } else {
            panic!("rc.exe failed to compile resource file");
        }
    }
}
