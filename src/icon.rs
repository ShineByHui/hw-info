//! 应用图标：同一套像素算法同时用于窗口图标、exe 资源与安装包。
//!
//! 图形按 64×64 设计：圆角底色上放一块深色芯片本体，四边各有一条引脚带。
//! 渲染时按目标尺寸缩放，并对每个像素做 4×4 超采样，小尺寸下边缘不发毛。

/// 主色，与界面强调色一致。
pub const ACCENT: u32 = 0x4f8cff;

/// 深色芯片本体（深蓝黑）。
const CHIP: [f32; 3] = [13.0 / 255.0, 18.0 / 255.0, 26.0 / 255.0];

/// 渲染 `size`×`size` 的 RGBA 像素。
pub fn rgba(size: u32) -> Vec<u8> {
    let size = size.max(1);
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let sample = 4;
    let step = 1.0 / sample as f32;

    for y in 0..size {
        for x in 0..size {
            let mut covered = 0u32;
            let mut color = [0.0f32; 3];
            for sy in 0..sample {
                for sx in 0..sample {
                    let px = (x as f32 + (sx as f32 + 0.5) * step) * 64.0 / size as f32;
                    let py = (y as f32 + (sy as f32 + 0.5) * step) * 64.0 / size as f32;
                    if let Some(rgb) = color_at(px, py) {
                        covered += 1;
                        for channel in 0..3 {
                            color[channel] += rgb[channel];
                        }
                    }
                }
            }
            let index = ((y * size + x) * 4) as usize;
            if covered == 0 {
                continue;
            }
            let count = covered as f32;
            pixels[index] = (color[0] / count * 255.0).round() as u8;
            pixels[index + 1] = (color[1] / count * 255.0).round() as u8;
            pixels[index + 2] = (color[2] / count * 255.0).round() as u8;
            pixels[index + 3] = (covered * 255 / (sample * sample)) as u8;
        }
    }
    pixels
}

/// 64×64 坐标系里某点的颜色，`None` 表示透明。
fn color_at(x: f32, y: f32) -> Option<[f32; 3]> {
    let accent = [
        (ACCENT >> 16) as u8 as f32 / 255.0,
        ((ACCENT >> 8) & 0xff) as u8 as f32 / 255.0,
        (ACCENT & 0xff) as u8 as f32 / 255.0,
    ];
    if !inside_round(x, y, 2.0, 62.0, 13.0) {
        return None;
    }
    if inside_round(x, y, 17.0, 47.0, 6.0) {
        return Some(CHIP);
    }
    // 四边的引脚带
    let in_band = |value: f32, from: f32, to: f32| value > from && value < to;
    let horizontal = in_band(x, 7.0, 57.0) && (in_band(y, 13.0, 17.0) || in_band(y, 47.0, 51.0));
    let vertical = in_band(y, 7.0, 57.0) && (in_band(x, 13.0, 17.0) || in_band(x, 47.0, 51.0));
    if horizontal || vertical {
        return Some(accent);
    }
    Some(accent)
}

/// 判断点是否落在 `[lo, hi]` 的圆角矩形里。
fn inside_round(x: f32, y: f32, lo: f32, hi: f32, radius: f32) -> bool {
    let cx = x.clamp(lo + radius, hi - radius);
    let cy = y.clamp(lo + radius, hi - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ICO 里打包的尺寸，覆盖任务栏、资源管理器与安装程序的常见需求。
    const ICO_SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

    /// 生成多尺寸 ICO 文件内容。
    pub fn ico() -> Vec<u8> {
        let images: Vec<(u32, Vec<u8>)> = ICO_SIZES
            .iter()
            .map(|size| (*size, rgba(*size)))
            .collect();

        let mut out = Vec::new();
        // ICONDIR
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(images.len() as u16).to_le_bytes());

        let mut offset = 6 + 16 * images.len() as u32;
        for (size, pixels) in &images {
            let data = dib(*size, pixels);
            let edge = if *size >= 256 { 0u8 } else { *size as u8 };
            out.push(edge);
            out.push(edge);
            out.push(0);
            out.push(0);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (size, pixels) in &images {
            out.extend_from_slice(&dib(*size, pixels));
        }
        out
    }

    /// 一个尺寸的 DIB：BITMAPINFOHEADER + 32 位 BGRA + AND 掩码。
    fn dib(size: u32, pixels: &[u8]) -> Vec<u8> {
        let mask_row = size.div_ceil(32) * 4;
        let mut out = Vec::with_capacity(40 + (size * size * 4) as usize + (mask_row * size) as usize);
        // BITMAPINFOHEADER
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(size as i32).to_le_bytes());
        out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(size * size * 4).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);

        // ICO 的位图自下而上存储，通道顺序为 BGRA。
        for row in (0..size).rev() {
            for column in 0..size {
                let index = ((row * size + column) * 4) as usize;
                out.push(pixels[index + 2]);
                out.push(pixels[index + 1]);
                out.push(pixels[index]);
                out.push(pixels[index + 3]);
            }
        }
        // AND 掩码：全 0 表示不透明，透明度由 alpha 通道决定。
        out.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
        out
    }

    #[test]
    fn renders_requested_size() {
        let pixels = rgba(32);
        assert_eq!(pixels.len(), 32 * 32 * 4);
        // 四角在圆角之外，应当透明；中心是芯片本体，不透明。
        assert_eq!(pixels[3], 0);
        let center = ((16 * 32 + 16) * 4) as usize;
        assert_eq!(pixels[center + 3], 255);
    }

    /// 生成 assets/icon.ico 供构建脚本与安装程序使用。
    #[test]
    #[ignore = "生成 assets/icon.ico 时手动执行：cargo test -- --ignored"]
    fn writes_icon_file() {
        std::fs::create_dir_all("assets").expect("创建 assets 目录");
        std::fs::write("assets/icon.ico", ico()).expect("写入 icon.ico");
    }
}
