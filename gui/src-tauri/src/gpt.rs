//! Reads the partition table of a stick image, to tell whether it has the partition that
//! `stick/build.sh --remember-wifi` adds.
use crate::error::{AppError, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const SECTOR: u64 = 512;
/// The label of the partition a stick saves its Wi-Fi networks on.
pub const SAVE_LABEL: &str = "LLMSAVE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    /// As sgdisk counts: from 1.
    pub number: u32,
    pub name: String,
    pub first_sector: u64,
}

/// The partitions in the GPT of `image`.
pub fn partitions(image: &Path) -> Result<Vec<Partition>> {
    let no_table = || AppError::msg(format!("{} has no GPT partition table", image.display()));
    let mut file = File::open(image)?;
    let mut header = [0u8; 92];
    file.seek(SeekFrom::Start(SECTOR))?;
    file.read_exact(&mut header).map_err(|_| no_table())?;
    if &header[..8] != b"EFI PART" {
        return Err(no_table());
    }
    let entries_at = u64::from_le_bytes(header[72..80].try_into().unwrap());
    let count = u32::from_le_bytes(header[80..84].try_into().unwrap());
    let size = u32::from_le_bytes(header[84..88].try_into().unwrap()) as usize;
    if !(128..=4096).contains(&size) || count > 1024 {
        return Err(no_table());
    }

    let mut found = Vec::new();
    let mut entry = vec![0u8; size];
    file.seek(SeekFrom::Start(entries_at * SECTOR))?;
    for index in 0..count {
        file.read_exact(&mut entry).map_err(|_| no_table())?;
        if entry[..16].iter().all(|b| *b == 0) {
            continue; // an unused slot
        }
        let name: Vec<u16> = entry[56..128]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        found.push(Partition {
            number: index + 1,
            name: String::from_utf16_lossy(&name),
            first_sector: u64::from_le_bytes(entry[32..40].try_into().unwrap()),
        });
    }
    Ok(found)
}

/// The partition of `image` that Wi-Fi networks are saved on, when it has one.
pub fn save_partition(image: &Path) -> Result<Option<Partition>> {
    Ok(partitions(image)?.into_iter().find(|p| p.name == SAVE_LABEL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A disk image with a GPT header and the given (name, first sector) entries.
    fn image_with(entries: &[(&str, u64)]) -> std::path::PathBuf {
        let mut disk = vec![0u8; 34 * SECTOR as usize];
        let header = SECTOR as usize;
        disk[header..header + 8].copy_from_slice(b"EFI PART");
        disk[header + 72..header + 80].copy_from_slice(&2u64.to_le_bytes());
        disk[header + 80..header + 84].copy_from_slice(&128u32.to_le_bytes());
        disk[header + 84..header + 88].copy_from_slice(&128u32.to_le_bytes());
        for (slot, (name, first)) in entries.iter().enumerate() {
            let at = 2 * SECTOR as usize + slot * 128;
            disk[at] = 0xaf; // any type but the empty one
            disk[at + 32..at + 40].copy_from_slice(&first.to_le_bytes());
            for (i, unit) in name.encode_utf16().enumerate() {
                disk[at + 56 + 2 * i..at + 58 + 2 * i].copy_from_slice(&unit.to_le_bytes());
            }
        }
        let path = std::env::temp_dir().join(format!(
            "llm-stick-gpt-{}-{}.img",
            std::process::id(),
            entries.len()
        ));
        File::create(&path).unwrap().write_all(&disk).unwrap();
        path
    }

    #[test]
    fn finds_the_save_partition_by_its_label() {
        let with = image_with(&[("LLMBOOT", 2048), ("LLMDATA", 616_448), ("LLMSAVE", 684_032)]);
        let save = save_partition(&with).unwrap().unwrap();
        assert_eq!((save.number, save.first_sector), (3, 684_032));

        let without = image_with(&[("LLMBOOT", 2048), ("LLMDATA", 616_448)]);
        assert_eq!(save_partition(&without).unwrap(), None);
        assert_eq!(partitions(&without).unwrap().len(), 2);

        std::fs::remove_file(with).unwrap();
        std::fs::remove_file(without).unwrap();
    }

    #[test]
    fn a_file_without_a_table_is_an_error() {
        let path = std::env::temp_dir().join(format!("llm-stick-gpt-{}-none.img", std::process::id()));
        File::create(&path).unwrap().write_all(&[0u8; 4096]).unwrap();
        assert!(partitions(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
