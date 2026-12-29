use serde::Serialize;
use shadow_rs::{SdResult, ShadowBuilder};
use std::fs::File;
use std::io::Write;
use tokei::LanguageType;

fn main() {
    println!("cargo:rerun-if-changed=../migrations");
    println!("cargo:rerun-if-changed=../web/dist/.vite/manifest.json");
    ShadowBuilder::builder().hook(sd_hooks).build().unwrap();
}

fn sd_hooks(file: &File) -> SdResult<()> {
    hook_tokei(file)?;
    #[cfg(not(debug_assertions))]
    hook_vite_manifest(file)?;
    Ok(())
}

fn hook_tokei(mut file: &File) -> SdResult<()> {
    // count codes at compile time
    let codes = {
        use tokei::{Config, Languages};

        #[derive(Serialize)]
        struct LanguageStat {
            language: String,
            lines: usize,
        }

        let paths = &[".", "../web/", "../scripts", "../migrations"];
        let excluded = &["target", "data", ".sqlx", "dist"];
        let output_languages = vec![
            LanguageType::Rust,
            // LanguageType::JavaScript, // js 大部分是编译脚本，剩下没有用到，不显示为好
            LanguageType::TypeScript,
            LanguageType::Html,
            LanguageType::Jsx,
            LanguageType::Tsx,
            LanguageType::Css,
            LanguageType::Sql,
        ];
        let config = Config {
            types: Some(output_languages),
            ..Config::default()
        };
        let mut languages = Languages::new();
        languages.get_statistics(paths, excluded, &config);
        let total = languages.total().code;
        let mut codes: Vec<LanguageStat> = Vec::new();
        for (lang, stats) in languages {
            codes.push(LanguageStat {
                language: lang.to_string(),
                lines: stats.code,
            });
        }
        codes.push(LanguageStat {
            language: "Total".to_string(),
            lines: total,
        });
        &serde_json::to_string(&codes).unwrap()
    };

    writeln!(file, "pub const CODES: &str = r#\"{}\"#;", codes)?;
    Ok(())
}

#[cfg(not(debug_assertions))]
fn hook_vite_manifest(mut file: &File) -> SdResult<()> {
    use serde::Deserialize;
    use shadow_rs::ShadowError;
    use std::collections::HashMap;
    use std::fs::read_to_string;
    #[derive(Deserialize)]
    struct ViteManifest {
        file: String,
    }

    let Ok(vite_manifest) = read_to_string("../web/dist/.vite/manifest.json") else {
        println!(concat!(
            "cargo::warning=`.vite/manifest.json` cannot be opened (it possibly does ",
            "not exist), built binary will produce unusable cache headers!"
        ));
        writeln!(file, "pub const VITE_MANIFEST_EXISTS: bool = false;")?;
        writeln!(file, "pub const VITE_MANIFEST_FILES: [&str ; 0] = [];")?;
        return Ok(());
    };

    let Ok(vite_manifest) = serde_json::from_str::<HashMap<String, ViteManifest>>(&vite_manifest)
    else {
        return Err(ShadowError::from(
            "JSON parse failed for .vite/manifest.json",
        ));
    };
    let files_len = vite_manifest.len();
    let files = vite_manifest
        .into_iter()
        .map(|i| format!("r#\"{}\"#", i.1.file))
        .collect::<Vec<_>>()
        .join(", ");

    writeln!(file, "pub const VITE_MANIFEST_EXISTS: bool = true;")?;
    writeln!(
        file,
        "pub const VITE_MANIFEST_FILES: [&str; {}] = [{}];",
        files_len, files
    )?;
    Ok(())
}
