use anyhow::{Context, Result, ensure};
use object::{
    LittleEndian, elf,
    read::elf::{ElfFile64, FileHeader},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug)]
pub(super) struct Image {
    pub soname: Option<String>,
    pub needs: BTreeMap<String, BTreeSet<String>>,
    pub exports: BTreeSet<String>,
}

fn name(raw: &[u8]) -> Result<String> {
    ensure!(
        !raw.is_empty()
            && raw.len() <= 255
            && raw
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || b".-+_".contains(c))
            && raw != b"."
            && raw != b"..",
        "invalid ELF name"
    );
    Ok(std::str::from_utf8(raw)?.to_owned())
}

pub(super) fn parse(data: &[u8]) -> Result<Image> {
    let file = ElfFile64::<LittleEndian>::parse(data)?;
    let header = file.elf_header();
    let e = file.endian();

    ensure!(
        header.e_machine(e) == elf::EM_AARCH64 && header.e_type(e) == elf::ET_DYN,
        "expected AArch64 shared object"
    );
    let sections = file.elf_section_table();
    let table = sections.dynamic_table(e, data)?;
    ensure!(!table.is_empty(), "missing ELF dynamic table");
    let mut image = Image::default();
    for d in table.iter() {
        match d.tag {
            elf::DT_NEEDED => {
                image.needs.entry(name(table.string(d)?)?).or_default();
            }
            elf::DT_SONAME => {
                image.soname = Some(name(table.string(d)?)?);
            }
            _ => {}
        }
    }

    if let Some((mut needs, i)) = sections.gnu_verneed(e, data)? {
        let strings = sections.strings(e, data, i)?;
        while let Some((need, mut aux)) = needs.next()? {
            let versions = image
                .needs
                .get_mut(&name(need.file(e, strings)?)?)
                .context("version without DT_NEEDED")?;

            while let Some(v) = aux.next()? {
                versions.insert(name(v.name(e, strings)?)?);
            }
        }
    }

    if let Some((mut defs, i)) = sections.gnu_verdef(e, data)? {
        let strings = sections.strings(e, data, i)?;
        while let Some((_, mut aux)) = defs.next()? {
            if let Some(v) = aux.next()? {
                image.exports.insert(name(v.name(e, strings)?)?);
            }
        }
    }

    Ok(image)
}
