use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub ram_gb: u32,
    pub min_stick_gb: u32,
    pub image_gb_approx: u32,
    pub cpu: &'static str,
    pub gpu: &'static str,
    pub firmware: &'static str,
    pub network: &'static str,
    pub repo: Option<&'static str>,
    pub quants: &'static [&'static str],
    pub includes: &'static [&'static str],
    pub model_files: &'static [&'static str],
    pub recommended_model: &'static str,
    pub notes: &'static str,
}

pub const PROFILES: &[HardwareProfile] = &[
    HardwareProfile {
        id: "ram16",
        title: "16 GB laptop",
        summary: "Fits a 16 GB machine. Loads the smaller 2-bit Qwen4 quantization.",
        ram_gb: 16,
        min_stick_gb: 32,
        image_gb_approx: 24,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("unsloth/Qwen4-35B-A3B-GGUF"),
        quants: &["UD-IQ2_XXS"],
        includes: &[],
        model_files: &[],
        recommended_model: "Qwen4-35B-A3B UD-IQ2_XXS (2-bit)",
        notes: "Integrated graphics often reserve about 2 GB, so a 16 GB laptop may look like 14 GB. The stick then uses the minimum 8,192-token context.",
    },
    HardwareProfile {
        id: "ram24",
        title: "24 GB machine",
        summary: "Same 2-bit Qwen4 model as 16 GB, with more room for a long context.",
        ram_gb: 24,
        min_stick_gb: 32,
        image_gb_approx: 24,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("unsloth/Qwen4-35B-A3B-GGUF"),
        quants: &["UD-IQ2_XXS"],
        includes: &[],
        model_files: &[],
        recommended_model: "Qwen4-35B-A3B UD-IQ2_XXS (2-bit)",
        notes: "A 24 GB guest loaded UD-IQ2_XXS with a 411,648-token context in the project's measurements.",
    },
    HardwareProfile {
        id: "ram32",
        title: "32 GB or more (default)",
        summary: "Puts both Qwen4 sizes on one stick. The machine loads the largest that fits.",
        ram_gb: 32,
        min_stick_gb: 64,
        image_gb_approx: 49,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("unsloth/Qwen4-35B-A3B-GGUF"),
        quants: &["UD-Q4_K_XL", "UD-IQ2_XXS"],
        includes: &[],
        model_files: &[],
        recommended_model: "Qwen4-35B-A3B UD-Q4_K_XL on 32 GB, UD-IQ2_XXS if less RAM is free",
        notes: "This is the default stick/build.sh image. A 32 GB laptop loaded the 4-bit model at about 11 tokens/s.",
    },
    HardwareProfile {
        id: "ram32_q4",
        title: "32 GB, 4-bit only",
        summary: "One larger quantization. Smaller image than the dual-quant default.",
        ram_gb: 32,
        min_stick_gb: 64,
        image_gb_approx: 37,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("unsloth/Qwen4-35B-A3B-GGUF"),
        quants: &["UD-Q4_K_XL"],
        includes: &[],
        model_files: &[],
        recommended_model: "Qwen4-35B-A3B UD-Q4_K_XL (4-bit)",
        notes: "Use this when every target machine has 32 GB or more and you want the higher-quality weights only.",
    },
    HardwareProfile {
        id: "gemma4",
        title: "24 GB, Gemma 4",
        summary: "Builds a stick from unsloth/gemma-4-26B-A4B-it-GGUF.",
        ram_gb: 24,
        min_stick_gb: 32,
        image_gb_approx: 18,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("unsloth/gemma-4-26B-A4B-it-GGUF"),
        quants: &[],
        includes: &["gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf"],
        model_files: &[],
        recommended_model: "gemma-4-26B-A4B-it UD-Q4_K_XL",
        notes: "The gemma-4 file is about 17 GB and needs a machine with 24 GB. It has been booted in a VM.",
    },
    HardwareProfile {
        id: "toy",
        title: "Toy model (pipeline test)",
        summary: "A 1 MB model so you can try build, boot, and write without a 49 GB download.",
        ram_gb: 4,
        min_stick_gb: 2,
        image_gb_approx: 1,
        cpu: "x86-64 with SSE4.2 or newer",
        gpu: "Not used. Inference runs on the CPU.",
        firmware: "UEFI, Secure Boot may stay on",
        network: "Wired Ethernet, USB Ethernet, or optional Wi-Fi",
        repo: Some("ggml-org/models"),
        quants: &[],
        includes: &["tinyllamas/stories260K.gguf"],
        model_files: &[],
        recommended_model: "stories260K (tiny test model)",
        notes: "For trying the GUI and scripts. The answers are not useful.",
    },
];

pub fn profile_by_id(id: &str) -> Option<&'static HardwareProfile> {
    PROFILES.iter().find(|p| p.id == id)
}

pub fn build_args(profile: &HardwareProfile, out: &str) -> Vec<String> {
    let mut args = vec!["--out".into(), out.into()];
    if let Some(repo) = profile.repo {
        args.push("--repo".into());
        args.push(repo.into());
    }
    for q in profile.quants {
        args.push("--quant".into());
        args.push((*q).into());
    }
    for inc in profile.includes {
        args.push("--include".into());
        args.push((*inc).into());
    }
    args
}

pub fn min_stick_bytes(profile: &HardwareProfile) -> u64 {
    (profile.min_stick_gb as u64) * 1_000_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_matches_build_sh() {
        let p = profile_by_id("ram32").unwrap();
        let args = build_args(p, "out/llm-stick.img");
        assert!(args.contains(&"--quant".into()));
        assert!(args.contains(&"UD-Q4_K_XL".into()));
        assert!(args.contains(&"UD-IQ2_XXS".into()));
        assert_eq!(p.min_stick_gb, 64);
        assert_eq!(p.image_gb_approx, 49);
    }

    #[test]
    fn sixteen_gb_uses_two_bit_quant_only() {
        let p = profile_by_id("ram16").unwrap();
        assert_eq!(p.quants, &["UD-IQ2_XXS"]);
        assert!(!p.quants.contains(&"UD-Q4_K_XL"));
        let args = build_args(p, "out/llm-stick-16g.img");
        assert_eq!(
            args,
            vec![
                "--out",
                "out/llm-stick-16g.img",
                "--repo",
                "unsloth/Qwen4-35B-A3B-GGUF",
                "--quant",
                "UD-IQ2_XXS"
            ]
        );
    }

    #[test]
    fn toy_profile_uses_include_glob() {
        let p = profile_by_id("toy").unwrap();
        let args = build_args(p, "out/tiny.img");
        assert!(args.windows(2).any(|w| w == ["--include", "tinyllamas/stories260K.gguf"]));
        assert_eq!(p.repo, Some("ggml-org/models"));
    }

    #[test]
    fn gemma_profile_needs_24gb() {
        let p = profile_by_id("gemma4").unwrap();
        assert_eq!(p.ram_gb, 24);
        assert!(p.includes[0].contains("gemma-4"));
    }

    #[test]
    fn unknown_profile_is_none() {
        assert!(profile_by_id("gpu-monster").is_none());
    }
}
