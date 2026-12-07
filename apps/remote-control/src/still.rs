//! Whether the picture changed, for hosts whose capture hands out a frame every
//! composition (WGC does) even when nothing moved.
//!
//! A still desktop would otherwise be encoded and sent 60 times a second, and an
//! encoder that pads to a rate (CBR, or peak-constrained VBR on older NVENC)
//! turns those identical pictures into a full bitrate. One 64x64 grid of the
//! frame, 4x4 point samples per cell, is 16 KB to read back and hash (32 KB on
//! an HDR desktop, whose scRGB picture needs the float grid: white is 1.0 there
//! and anything brighter is 2-10, which an 8-bit grid would clamp away).

use anyhow::Result;
use windows::{
    Win32::Graphics::{
        Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
        Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_POINT,
            D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_SAMPLER_DESC,
            D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_STAGING, D3D11_VIEWPORT, ID3D11PixelShader,
            ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
            ID3D11Texture2D, ID3D11VertexShader,
        },
        Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM},
    },
    core::{s, Interface, PCSTR},
};

use crate::gpu::{compile_hlsl, Gpu};

/// Cells per edge: 30x17 pixels each at 1080p, 16 KB of readback.
const GRID: u32 = 64;

const HLSL: &str = r#"
Texture2D<float4> src : register(t0);
SamplerState smp : register(s0);

struct VsOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VsOut vs_main(uint id : SV_VertexID) {
    VsOut o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// Mean of a 4x4 grid of point samples inside this cell, so a thin change (a
// caret, a clock digit) still moves the cell it lands in.
float4 ps_grid(VsOut i) : SV_Target {
    float cell = 1.0 / 64.0;
    float2 base = floor(i.uv * 64.0) * cell;
    float4 sum = 0;
    [unroll] for (int y = 0; y < 4; y++) {
        [unroll] for (int x = 0; x < 4; x++) {
            sum += src.SampleLevel(smp, base + (float2(x, y) + 0.5) * (cell / 4.0), 0);
        }
    }
    return sum * (1.0 / 16.0);
}
"#;

pub struct Still {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    rast: ID3D11RasterizerState,
    grid: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    /// Bytes the grid takes per row of `GRID` cells (`GRID * 4`, or 8 in float).
    row_bytes: usize,
    vp: D3D11_VIEWPORT,
    /// The picture texture the view was made for, and the hash the last
    /// changed() call left behind.
    view: Option<(isize, ID3D11ShaderResourceView)>,
    last: Option<u64>,
}

impl Still {
    /// `fp16` for an HDR desktop, whose pictures are `R16G16B16A16_FLOAT`.
    pub fn new(gpu: &Gpu, fp16: bool) -> Result<Still> {
        unsafe {
            let make_ps = |entry: PCSTR, label: &str| -> Result<ID3D11PixelShader> {
                let bytes = compile_hlsl(HLSL, entry, s!("ps_5_0"))?;
                let mut ps = None;
                gpu.device.CreatePixelShader(&bytes, None, Some(&mut ps))?;
                ps.ok_or_else(|| anyhow::anyhow!("no {label} pixel shader"))
            };
            let vs_bytes = compile_hlsl(HLSL, s!("vs_main"), s!("vs_5_0"))?;
            let mut vs = None;
            gpu.device.CreateVertexShader(&vs_bytes, None, Some(&mut vs))?;
            let ps = make_ps(s!("ps_grid"), "grid")?;
            let vs = vs.ok_or_else(|| anyhow::anyhow!("no still-screen vertex shader"))?;

            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            gpu.device.CreateSamplerState(&sd, Some(&mut sampler))?;
            let rd = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: false.into(),
                ..Default::default()
            };
            let mut rast = None;
            gpu.device.CreateRasterizerState(&rd, Some(&mut rast))?;

            let format = if fp16 { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_R8G8B8A8_UNORM };
            let grid = crate::capture::surface_texture(gpu, GRID, GRID, format, 0)?;
            let mut rtv = None;
            gpu.device.CreateRenderTargetView(&grid, None, Some(&mut rtv))?;

            let mut desc = Default::default();
            grid.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            gpu.device.CreateTexture2D(&desc, None, Some(&mut staging))?;

            let row_bytes = GRID as usize * if fp16 { 8 } else { 4 };
            Ok(Still {
                vs,
                ps,
                sampler: sampler.ok_or_else(|| anyhow::anyhow!("no sampler"))?,
                rast: rast.ok_or_else(|| anyhow::anyhow!("no rasterizer state"))?,
                grid,
                rtv: rtv.ok_or_else(|| anyhow::anyhow!("no grid view"))?,
                staging: staging.ok_or_else(|| anyhow::anyhow!("no staging texture"))?,
                row_bytes,
                vp: D3D11_VIEWPORT { Width: GRID as f32, Height: GRID as f32, MaxDepth: 1.0, ..Default::default() },
                view: None,
                last: None,
            })
        }
    }

    /// Whether image differs from the picture the previous call saw.
    pub fn changed(&mut self, gpu: &Gpu, image: &ID3D11Texture2D) -> Result<bool> {
        let hash = self.hash(gpu, image)?;
        let changed = self.last != Some(hash);
        self.last = Some(hash);
        Ok(changed)
    }

    fn hash(&mut self, gpu: &Gpu, image: &ID3D11Texture2D) -> Result<u64> {
        unsafe {
            let key = image.as_raw() as isize;
            if self.view.as_ref().is_none_or(|(k, _)| *k != key) {
                let mut srv = None;
                gpu.device.CreateShaderResourceView(image, None, Some(&mut srv))?;
                self.view = Some((key, srv.ok_or_else(|| anyhow::anyhow!("no picture view"))?));
            }
            let srv = &self.view.as_ref().expect("created above").1;

            let c = &gpu.ctx;
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.RSSetState(&self.rast);
            c.RSSetViewports(Some(&[self.vp]));
            c.OMSetBlendState(None, None, u32::MAX);
            c.OMSetDepthStencilState(None, 0);
            c.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(srv.clone())]));
            c.Draw(3, 0);
            // Unbind so the copy below cannot race the draw and the encoder sees clean slots.
            c.OMSetRenderTargets(Some(&[None]), None);
            c.PSSetShaderResources(0, Some(&[None]));

            c.CopyResource(&self.staging, &self.grid);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for y in 0..GRID as usize {
                let row = std::slice::from_raw_parts(
                    (m.pData as *const u8).add(y * m.RowPitch as usize),
                    self.row_bytes,
                );
                for &b in row {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
            c.Unmap(&self.staging, 0);
            Ok(h)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills a picture texture with one colour: a redraw that changes nothing
    /// visible must not look like a change.
    fn fill(gpu: &Gpu, tex: &ID3D11Texture2D, b: u8) {
        let (w, h) = (256usize, 144usize);
        let px = [b, b, b, 255];
        let row: Vec<u8> = px.iter().copied().cycle().take(w * 4).collect();
        let buf: Vec<u8> = row.iter().copied().cycle().take(w * 4 * h).collect();
        unsafe { gpu.ctx.UpdateSubresource(tex, 0, None, buf.as_ptr() as _, (w * 4) as u32, 0) };
    }

    #[test]
    fn sees_a_change_only_when_the_picture_changes() {
        let Ok(gpu) = Gpu::default_adapter() else { return };
        let mut still = Still::new(&gpu, false).expect("still check");
        let tex = crate::capture::bgra_texture(&gpu, 256, 144, 0).expect("picture");

        fill(&gpu, &tex, 0x20);
        assert!(still.changed(&gpu, &tex).expect("first picture"), "the first picture is always news");
        assert!(!still.changed(&gpu, &tex).expect("same picture"), "a redraw of the same picture is not a change");

        fill(&gpu, &tex, 0x70);
        assert!(still.changed(&gpu, &tex).expect("new picture"), "a different picture is a change");
    }

    /// scRGB half bits for one grey level and 1.0 alpha.
    fn fill_hdr(gpu: &Gpu, tex: &ID3D11Texture2D, value: u16) {
        let (w, h) = (256usize, 144usize);
        let px = [value, value, value, 0x3c00];
        let row: Vec<u16> = px.iter().copied().cycle().take(w * 4).collect();
        let buf: Vec<u16> = row.iter().copied().cycle().take(w * 4 * h).collect();
        unsafe { gpu.ctx.UpdateSubresource(tex, 0, None, buf.as_ptr() as _, (w * 8) as u32, 0) };
    }

    /// Bright HDR content: 2.5 and 3.0 are the same white to an 8-bit grid, and
    /// two different pictures to the float grid an HDR desktop needs.
    #[test]
    fn sees_a_change_in_bright_hdr_content() {
        let Ok(gpu) = Gpu::default_adapter() else { return };
        let mut still = Still::new(&gpu, true).expect("still check");
        let tex = crate::capture::fp16_texture(&gpu, 256, 144, 0).expect("picture");

        fill_hdr(&gpu, &tex, 0x4100); // 2.5
        assert!(still.changed(&gpu, &tex).expect("first picture"), "the first picture is always news");
        assert!(!still.changed(&gpu, &tex).expect("same picture"), "a redraw of the same picture is not a change");

        fill_hdr(&gpu, &tex, 0x4200); // 3.0, brighter but still clipped to white in 8 bits
        assert!(still.changed(&gpu, &tex).expect("brighter picture"), "brighter content is a change");
    }
}
