//! Al compilar para Windows incrusta en el .exe el icono (el mismo casco de
//! `src/logo.rs`) y los datos de versión. Genera un `.ico` y un `.rc` en
//! `OUT_DIR`, y pasa el `.rc` al enlazador: `zig cc` (vía cargo-zigbuild)
//! compila los archivos de recursos de Windows por sí mismo.
//! Al compilar para Linux genera el icono en PNG que instala `src/linux.rs`.

#[path = "src/logo.rs"]
mod logo;

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=src/logo.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var("OUT_DIR").unwrap();
    let out = Path::new(&out);
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => {}
        Ok("linux") => return std::fs::write(out.join("lugh.png"), png(256, &logo::rgba(256))).unwrap(),
        _ => return,
    }

    let ico = out.join("lugh.ico");
    std::fs::write(&ico, ico_file(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).unwrap();

    let version = env!("CARGO_PKG_VERSION");
    let v: Vec<&str> = version.split('.').collect();
    let rc = format!(
        r#"1 ICON "lugh.ico"

1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS 0x4
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "0C0A04B0"
    BEGIN
      VALUE "FileDescription", "Lugh"
      VALUE "ProductName", "Lugh"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "Lugh.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0C0A, 1200
  END
END
"#,
        a = v[0],
        b = v[1],
        c = v[2],
    );
    let rc_path = out.join("lugh.rc");
    std::fs::write(&rc_path, rc).unwrap();
    println!("cargo:rustc-link-arg-bins={}", rc_path.display());
}

/// Archivo .ico con una imagen PNG por tamaño (formato admitido desde Windows Vista).
fn ico_file(sizes: &[u32]) -> Vec<u8> {
    let pngs: Vec<Vec<u8>> = sizes.iter().map(|&n| png(n, &logo::rgba(n))).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&n, data) in sizes.iter().zip(&pngs) {
        let dim = if n >= 256 { 0 } else { n as u8 }; // 0 significa 256
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planos
        out.extend_from_slice(&32u16.to_le_bytes()); // bits por píxel
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in pngs {
        out.extend_from_slice(&data);
    }
    out
}

/// PNG RGBA mínimo, con zlib en bloques sin comprimir (no hace falta más).
fn png(n: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((n * 4 + 1) * n) as usize);
    for row in rgba.chunks((n * 4) as usize) {
        raw.push(0); // filtro "ninguno"
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push((i == blocks.len() - 1) as u8);
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&n.to_be_bytes());
    ihdr.extend_from_slice(&n.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", &ihdr), (b"IDAT", &z), (b"IEND", &Vec::new())] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}
