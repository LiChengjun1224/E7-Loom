//! D3D11 计算着色器。每个识别器复用设备、纹理和视图，驱动不可用时保留 CPU 通路。
use image::RgbImage;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::{
    Direct3D::{D3D_DRIVER_TYPE_HARDWARE, Fxc::D3DCompile},
    Direct3D11::*,
    Dxgi::Common::*,
};
use windows::core::{Result, s};

fn shader(device: &ID3D11Device, source: &[u8]) -> Result<ID3D11ComputeShader> {
    let mut code = None;
    let mut shader = None;
    unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            None,
            None,
            None,
            s!("main"),
            s!("cs_5_0"),
            0,
            0,
            &mut code,
            None,
        )?;
        let code = code.unwrap();
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast(), code.GetBufferSize());
        device.CreateComputeShader(bytes, None, Some(&mut shader))?;
    }
    Ok(shader.unwrap())
}

fn texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    bind: D3D11_BIND_FLAG,
) -> Result<ID3D11Texture2D> {
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R32_UINT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BindFlags: bind.0 as u32,
        ..Default::default()
    };
    if bind.0 == 0 {
        desc.Usage = D3D11_USAGE_STAGING;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    }
    let mut tex = None;
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut tex))?;
    }
    Ok(tex.unwrap())
}

struct Buffers {
    shape: (u32, u32, u32),
    input: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    output: ID3D11Texture2D,
    target: ID3D11UnorderedAccessView,
    readback: ID3D11Texture2D,
}
impl Buffers {
    fn new(device: &ID3D11Device, shape: (u32, u32, u32)) -> Result<Self> {
        let (width, rows, results) = shape;
        let input = texture(device, width, rows, D3D11_BIND_SHADER_RESOURCE)?;
        let output = texture(device, width, results, D3D11_BIND_UNORDERED_ACCESS)?;
        let readback = texture(device, width, results, D3D11_BIND_FLAG(0))?;
        let (mut view, mut target) = (None, None);
        unsafe {
            device.CreateShaderResourceView(&input, None, Some(&mut view))?;
            device.CreateUnorderedAccessView(&output, None, Some(&mut target))?;
        }
        Ok(Self {
            shape,
            input,
            view: view.unwrap(),
            output,
            target: target.unwrap(),
            readback,
        })
    }
}

struct Engine {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    program: ID3D11ComputeShader,
    buffers: Option<Buffers>,
    upload: Vec<u32>,
}
impl Engine {
    fn new() -> Result<Self> {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let device = device.unwrap();
        let program = shader(&device, include_bytes!("dots.hlsl"))?;
        Ok(Self {
            device,
            context: context.unwrap(),
            program,
            buffers: None,
            upload: Vec::new(),
        })
    }

    fn run(
        &mut self,
        roi: &RgbImage,
        templates: &[&RgbImage],
        scores: &mut Vec<u32>,
    ) -> Result<()> {
        let (w, h) = roi.dimensions();
        let layers = templates.len() as u32;
        let rows = h + 1 + templates.iter().map(|t| 1 + t.height()).sum::<u32>();
        let shape = (w, rows, h * layers);
        if self.buffers.as_ref().map(|b| b.shape) != Some(shape) {
            self.buffers = Some(Buffers::new(&self.device, shape)?);
        }
        let buf = self.buffers.as_ref().unwrap();
        // 首行为尺寸及模板索引，后面每张图均以自身宽高开头。
        let data = &mut self.upload;
        data.resize((w * rows) as usize, 0);
        let mut base = 0u32;
        for (i, img) in std::iter::once(roi)
            .chain(templates.iter().copied())
            .enumerate()
        {
            if i != 0 {
                data[i + 1] = base;
            }
            let start = (base * w) as usize;
            data[start] = img.width();
            data[start + 1] = img.height();
            for (src, dst) in img
                .rows()
                .zip(data[start + w as usize..].chunks_mut(w as usize))
            {
                for (p, v) in src.zip(dst) {
                    *v = u32::from_le_bytes([p[0], p[1], p[2], 0]);
                }
            }
            base += 1 + img.height();
        }
        let c = &self.context;
        scores.resize((w * h * layers) as usize, 0);
        unsafe {
            c.UpdateSubresource(&buf.input, 0, None, data.as_ptr().cast(), w * 4, 0);
            c.CSSetShader(&self.program, None);
            c.CSSetShaderResources(0, Some(&[Some(buf.view.clone())]));
            c.CSSetUnorderedAccessViews(0, 1, Some(&Some(buf.target.clone())), None);
            c.Dispatch(w.div_ceil(8), h.div_ceil(8), layers);
            c.CSSetUnorderedAccessViews(0, 1, Some(&None), None);
            c.CSSetShaderResources(0, Some(&[None]));
            c.CopyResource(&buf.readback, &buf.output);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&buf.readback, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (y, row) in scores.chunks_mut(w as usize).enumerate() {
                let src = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                std::ptr::copy_nonoverlapping(src, row.as_mut_ptr().cast(), row.len() * 4);
            }
            c.Unmap(&buf.readback, 0);
        }
        Ok(())
    }
}

// 识别器销毁时释放设备和驱动资源，避免在 Windows 线程退出阶段析构 COM 对象。
#[derive(Default)]
pub(crate) struct Accelerator(OnceLock<Mutex<Option<Engine>>>);

#[cfg(test)]
thread_local! { static COMPLETED:std::cell::Cell<usize>=const {std::cell::Cell::new(0)}; }
#[cfg(test)]
pub(crate) fn completed() -> usize {
    COMPLETED.get()
}

impl Accelerator {
    pub(crate) fn coarse(
        &self,
        roi: &RgbImage,
        templates: &[&RgbImage],
        scores: &mut Vec<u32>,
    ) -> Option<()> {
        let (w, h) = roi.dimensions();
        let atlas_rows = h.saturating_add(1).saturating_add(
            templates
                .iter()
                .map(|t| 1u32.saturating_add(t.height()))
                .sum::<u32>(),
        );
        if templates.is_empty()
            || templates.len() > 32
            || h == 0
            || w < templates.len() as u32 + 2
            || w > 1024
            || h > 512
            || atlas_rows > 16_384
            || h.saturating_mul(templates.len() as u32) > 16_384
            || templates.iter().any(|t| {
                t.width() > w
                    || t.height() > h
                    || u64::from(t.width()) * u64::from(t.height()) * 3 * 65025 > u32::MAX as u64
            })
        {
            return None;
        }
        let slot = self.0.get_or_init(|| {
            Mutex::new(
                Engine::new()
                    .map_err(|e| log::warn!("GPU 粗筛不可用，回退 CPU：{e}"))
                    .ok(),
            )
        });
        let mut engine = slot.try_lock().ok()?;
        match engine.as_mut()?.run(roi, templates, scores) {
            Ok(result) => {
                #[cfg(test)]
                COMPLETED.set(COMPLETED.get() + 1);
                Some(result)
            }
            Err(error) => {
                log::warn!("GPU 粗筛失败，回退 CPU：{error}");
                *engine = None;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shader_compiles_on_software_device() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
        }
        let device = device.unwrap();
        let program = shader(&device, include_bytes!("dots.hlsl")).unwrap();
        let mut engine = Engine {
            device,
            context: context.unwrap(),
            program,
            buffers: None,
            upload: Vec::new(),
        };
        for (w, h) in [(31, 53), (31, 53), (42, 79)] {
            let image = RgbImage::from_fn(w, h, |x, y| {
                image::Rgb([(x * 47 + y) as u8, (y * 79 + x) as u8, (x * y) as u8])
            });
            let a = image::imageops::crop_imm(&image, 4, 8, 11, 12).to_image();
            let b = image::imageops::crop_imm(&image, 9, 6, 16, 18).to_image();
            let mut v = Vec::new();
            engine.run(&image, &[&a, &b], &mut v).unwrap();
            for (i, t) in [&a, &b].into_iter().enumerate() {
                for y in 0..=h - t.height() {
                    for x in 0..=w - t.width() {
                        let expected: u32 = t
                            .enumerate_pixels()
                            .map(|(dx, dy, p)| {
                                (0..3)
                                    .map(|k| {
                                        p[k] as u32 * image.get_pixel(x + dx, y + dy)[k] as u32
                                    })
                                    .sum::<u32>()
                            })
                            .sum();
                        assert_eq!(v[i * (w * h) as usize + (y * w + x) as usize], expected);
                    }
                }
            }
        }
    }
}
