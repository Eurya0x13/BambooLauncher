use super::*;
use qrcodegen::{QrCode, QrCodeEcc};
use std::net::IpAddr;

const PREFIX: &str = "bamboo-lan:1/";

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || (cfg!(test) && ip.is_loopback())
}

pub fn addresses() -> Result<Vec<Ipv4Addr>> {
    let mut list = if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|iface| match iface.ip() {
            IpAddr::V4(ip) if local(ip) && !ip.is_loopback() => Some(ip),
            _ => None,
        })
        .collect::<Vec<_>>();
    list.sort_unstable();
    list.dedup();

    // Prefer the route selected by the OS. UDP connect here sends no data.
    if let Ok(sock) = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        && sock.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).is_ok()
        && let Ok(addr) = sock.local_addr()
        && let Some(i) = list.iter().position(|ip| *ip == addr.ip())
    {
        list.swap(0, i);
    }

    ensure!(
        !list.is_empty(),
        tr!("未找到局域网地址，请先连接 Wi-Fi 或有线网络。")
    );

    Ok(list)
}

#[derive(Clone)]
pub(super) struct Invite {
    pub addr: SocketAddrV4,
    pub key: [u8; 32],
}
impl Invite {
    pub fn new(ip: Ipv4Addr, port: u16) -> Result<Self> {
        ensure!(local(ip), tr!("请选择局域网地址"));
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!(tr!("无法创建配对码")))?;

        Ok(Self {
            addr: SocketAddrV4::new(ip, port),
            key,
        })
    }

    pub fn text(&self) -> String {
        format!("{PREFIX}{}/{}", self.addr, hex::encode(self.key))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let invalid = tr!("局域网配对码无效");
        let (addr, key) = text
            .trim()
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once('/'))
            .context(invalid)?;
        let addr = addr.parse::<SocketAddrV4>().context(invalid)?;

        ensure!(local(*addr.ip()) && addr.port() > 0, invalid);
        let mut bytes = [0; 32];
        hex::decode_to_slice(key, &mut bytes).context(invalid)?;

        Ok(Self { addr, key: bytes })
    }
}

pub fn qr_png(code: &str) -> Result<Vec<u8>> {
    let qr = QrCode::encode_text(code, QrCodeEcc::Medium)
        .map_err(|_| anyhow::anyhow!(tr!("无法创建配对码")))?;
    let side = (qr.size() as u32 + 8) * 6;
    let image = image::GrayImage::from_fn(side, side, |x, y| {
        image::Luma([if qr.get_module((x / 6) as i32 - 4, (y / 6) as i32 - 4) {
            0
        } else {
            255
        }])
    });
    let mut buf = std::io::Cursor::new(Vec::new());

    image.write_to(&mut buf, image::ImageFormat::Png)?;

    Ok(buf.into_inner())
}

pub fn invitation_from_image(path: &Path) -> Result<String> {
    let f = File::open(path)?;
    let info = f.metadata()?;
    ensure!(
        info.is_file() && info.len() <= 16 * 1024 * 1024,
        tr!("配对图片过大")
    );
    let mut decoder = image::ImageReader::new(std::io::BufReader::new(f)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(96 * 1024 * 1024);
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    decoder.limits(limits);
    let mut image = decoder.decode()?.into_luma8();
    ensure!(
        u64::from(image.width()) * u64::from(image.height()) <= 16_000_000,
        tr!("配对图片过大")
    );
    let mut scanner = quircs::Quirc::default();
    if let Some(code) = scan(&mut scanner, &image) {
        return Ok(code);
    }

    // On launcher screenshots the surrounding UI can dominate Quirc's global
    // threshold. Retry the high-contrast code using the same bounded buffers.
    for value in image.iter_mut() {
        *value = if *value < 128 { 0 } else { 255 };
    }

    scan(&mut scanner, &image).context(tr!("图片中没有可用的 Bamboo 配对码"))
}

fn scan(scanner: &mut quircs::Quirc, image: &image::GrayImage) -> Option<String> {
    for symbol in scanner
        .identify(image.width() as usize, image.height() as usize, image)
        .flatten()
    {
        if let Ok(data) = symbol.decode()
            && let Ok(text) = std::str::from_utf8(&data.payload)
            && let Ok(invite) = Invite::parse(text)
        {
            return Some(invite.text());
        }
    }

    None
}

/// A tightly packed Camera2 Y plane. Only accept a complete, local Bamboo invitation.
pub fn invitation_from_luma(width: u32, height: u32, pixels: Vec<u8>) -> Option<String> {
    if !(1..=1280).contains(&width)
        || !(1..=1280).contains(&height)
        || width * height > 1280 * 720
        || pixels.len() != (width * height) as usize
    {
        return None;
    }

    let frame = image::GrayImage::from_raw(width, height, pixels)?;
    scan(&mut quircs::Quirc::default(), &frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_accepts_rotated_pairing_only_and_rejects_bad_planes() -> Result<()> {
        let code = Invite::new(Ipv4Addr::new(192, 168, 1, 2), 7654)?.text();
        for text in [
            &*code,
            "https://example.org",
            &code.replace("192.168.1.2", "8.8.8.8"),
        ] {
            let mut frame = image::load_from_memory(&qr_png(text)?)?.into_luma8();
            for _ in 0..4 {
                let result = invitation_from_luma(frame.width(), frame.height(), frame.to_vec());
                assert_eq!(result.as_deref(), (text == code).then_some(text));
                frame = image::imageops::rotate90(&frame);
            }
        }

        assert!(invitation_from_luma(0, 0, vec![]).is_none());
        assert!(invitation_from_luma(1, 1, vec![0, 1]).is_none());
        assert!(invitation_from_luma(1280, 720, vec![0]).is_none());
        assert!(invitation_from_luma(u32::MAX, 1, vec![]).is_none());
        Ok(())
    }
}
