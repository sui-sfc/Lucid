//! Windows 向けビルドで lucid.exe にアイコンとバージョン情報を埋め込む。
//! エクスプローラー・タスクバー・ショートカットに出るアイコンはここで入れたものになる。

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/lucid.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    windows_resource();
}

#[cfg(windows)]
fn windows_resource() {
    use std::path::PathBuf;
    // ホストではなくビルド対象が Windows のときだけ埋め込む
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let ico = PathBuf::from(&dir).join("assets/icon/lucid.ico").to_string_lossy().replace('\\', "/");
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<u32> = ver.split(['.', '-']).take(3).map(|s| s.parse().unwrap_or(0)).collect();
    let (a, b, c) = (nums[0], nums.get(1).copied().unwrap_or(0), nums.get(2).copied().unwrap_or(0));
    // 番号 1 のアイコンが exe の既定アイコンになる (ウィンドウ側も同じ番号を読む)
    let rc = format!(
        r#"#include <winver.h>
1 ICON "{ico}"
VS_VERSION_INFO VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "sui-sfc"
      VALUE "FileDescription", "Lucid"
      VALUE "FileVersion", "{ver}"
      VALUE "InternalName", "lucid"
      VALUE "LegalCopyright", "(c) sui-sfc, MIT License"
      VALUE "OriginalFilename", "lucid.exe"
      VALUE "ProductName", "Lucid"
      VALUE "ProductVersion", "{ver}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("lucid.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap();
}
