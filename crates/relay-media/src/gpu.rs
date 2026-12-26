//! D3D11 video processing shared by capture, encoding and presentation.
//! Inputs and outputs must belong to the same D3D11 device.
use crate::{MediaError, Rect, Result, Size};
use std::{collections::HashMap, mem::ManuallyDrop};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{Direct3D11::*, Dxgi::Common::*},
    },
    core::Interface,
};

fn failure(operation: &str, e: impl std::fmt::Display) -> MediaError {
    MediaError::Capture(format!("{operation}: {e}"))
}

fn rect(r: Rect) -> Result<RECT> {
    let right = i64::from(r.x) + i64::from(r.width);
    let bottom = i64::from(r.y) + i64::from(r.height);
    if r.width == 0 || r.height == 0 || right > i64::from(i32::MAX) || bottom > i64::from(i32::MAX)
    {
        return Err(MediaError::InvalidConfig("invalid video rectangle".into()));
    }
    Ok(RECT {
        left: r.x,
        top: r.y,
        right: right as i32,
        bottom: bottom as i32,
    })
}

/// Persistent GPU conversion and scaling. Views are cached with a fixed bound.
pub struct VideoBlitter {
    device: ID3D11Device,
    video_device: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    inputs: HashMap<(usize, u32), ID3D11VideoProcessorInputView>,
    outputs: HashMap<(usize, u32), ID3D11VideoProcessorOutputView>,
    input_size: Size,
    output_size: Size,
}

/// An optional BGRA layer blended over the primary video stream.
pub struct VideoLayer<'a> {
    pub texture: &'a ID3D11Texture2D,
    pub slice: u32,
    pub source: Rect,
    pub destination: Rect,
}

impl VideoBlitter {
    pub fn new(
        device: &ID3D11Device,
        input: Size,
        output: Size,
        input_format: DXGI_FORMAT,
        output_format: DXGI_FORMAT,
        fps: u32,
    ) -> Result<Self> {
        input.bgra_len()?;
        output.bgra_len()?;
        if fps == 0 || fps > 240 {
            return Err(MediaError::InvalidConfig("invalid video rate".into()));
        }
        unsafe {
            let video_device: ID3D11VideoDevice = device
                .cast()
                .map_err(|e| failure("query video device", e))?;
            let immediate = device
                .GetImmediateContext()
                .map_err(|e| failure("get device context", e))?;
            let context: ID3D11VideoContext = immediate
                .cast()
                .map_err(|e| failure("query video context", e))?;
            let rate = DXGI_RATIONAL {
                Numerator: fps,
                Denominator: 1,
            };
            let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: rate,
                InputWidth: input.width,
                InputHeight: input.height,
                OutputFrameRate: rate,
                OutputWidth: output.width,
                OutputHeight: output.height,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let enumerator = video_device
                .CreateVideoProcessorEnumerator(&desc)
                .map_err(|e| failure("create video processor enumerator", e))?;
            let input_support = enumerator
                .CheckVideoProcessorFormat(input_format)
                .map_err(|e| failure("check video input format", e))?;
            let output_support = enumerator
                .CheckVideoProcessorFormat(output_format)
                .map_err(|e| failure("check video output format", e))?;
            if input_support & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_INPUT.0 as u32 == 0
                || output_support & D3D11_VIDEO_PROCESSOR_FORMAT_SUPPORT_OUTPUT.0 as u32 == 0
            {
                return Err(MediaError::Unsupported(
                    "D3D11 video format conversion unavailable".into(),
                ));
            }
            let processor = video_device
                .CreateVideoProcessor(&enumerator, 0)
                .map_err(|e| failure("create video processor", e))?;
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA {
                        A: 1.0,
                        ..Default::default()
                    },
                },
            };
            context.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            context.VideoProcessorSetOutputAlphaFillMode(
                &processor,
                D3D11_VIDEO_PROCESSOR_ALPHA_FILL_MODE_OPAQUE,
                0,
            );
            context.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            if let Ok(context1) = context.cast::<ID3D11VideoContext1>() {
                let color = |f| {
                    if f == DXGI_FORMAT_NV12 {
                        DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709
                    } else {
                        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                    }
                };
                context1.VideoProcessorSetStreamColorSpace1(&processor, 0, color(input_format));
                context1.VideoProcessorSetOutputColorSpace1(&processor, color(output_format));
            } else {
                let rgb = D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 1 << 2 };
                let yuv = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: (1 << 2) | (1 << 4),
                };
                context.VideoProcessorSetStreamColorSpace(
                    &processor,
                    0,
                    if input_format == DXGI_FORMAT_NV12 {
                        &yuv
                    } else {
                        &rgb
                    },
                );
                context.VideoProcessorSetOutputColorSpace(
                    &processor,
                    if output_format == DXGI_FORMAT_NV12 {
                        &yuv
                    } else {
                        &rgb
                    },
                );
            }
            Ok(Self {
                device: device.clone(),
                video_device,
                context,
                enumerator,
                processor,
                inputs: HashMap::new(),
                outputs: HashMap::new(),
                input_size: input,
                output_size: output,
            })
        }
    }

    /// Scale and convert without reading pixels back to the CPU.
    pub fn blit(
        &mut self,
        input: &ID3D11Texture2D,
        input_slice: u32,
        output: &ID3D11Texture2D,
        output_slice: u32,
        source: Rect,
        destination: Rect,
    ) -> Result<()> {
        self.blit_layers(
            (input, input_slice),
            (output, output_slice),
            source,
            destination,
            &[],
        )
    }

    fn input_view(
        &mut self,
        input: &ID3D11Texture2D,
        slice: u32,
    ) -> Result<ID3D11VideoProcessorInputView> {
        unsafe {
            let owner = input
                .GetDevice()
                .map_err(|e| failure("query texture device", e))?;
            if owner.as_raw() != self.device.as_raw() {
                return Err(MediaError::Unsupported("cross-device video blit".into()));
            }
            let key = (input.as_raw() as usize, slice);
            if !self.inputs.contains_key(&key) {
                if self.inputs.len() >= 32 {
                    self.inputs.clear();
                }
                let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: slice,
                        },
                    },
                };
                let mut view = None;
                self.video_device
                    .CreateVideoProcessorInputView(input, &self.enumerator, &desc, Some(&mut view))
                    .map_err(|e| failure("create video input view", e))?;
                self.inputs.insert(
                    key,
                    view.ok_or_else(|| failure("create video input view", "empty view"))?,
                );
            }
            Ok(self.inputs[&key].clone())
        }
    }

    /// Blend up to two BGRA overlays when the driver supports multiple streams.
    pub fn blit_layers(
        &mut self,
        input: (&ID3D11Texture2D, u32),
        output: (&ID3D11Texture2D, u32),
        source: Rect,
        destination: Rect,
        layers: &[VideoLayer<'_>],
    ) -> Result<()> {
        let (input, input_slice) = input;
        let (output, output_slice) = output;
        let source = rect(source)?;
        let destination = rect(destination)?;
        let full = RECT {
            left: 0,
            top: 0,
            right: self.output_size.width as i32,
            bottom: self.output_size.height as i32,
        };
        if source.left < 0
            || source.top < 0
            || source.right > self.input_size.width as i32
            || source.bottom > self.input_size.height as i32
            || destination.left < 0
            || destination.top < 0
            || destination.right > full.right
            || destination.bottom > full.bottom
        {
            return Err(MediaError::InvalidConfig(
                "video rectangle outside texture".into(),
            ));
        }
        if layers.len() > 2 {
            return Err(MediaError::InvalidConfig("too many video layers".into()));
        }
        let mut views = vec![self.input_view(input, input_slice)?];
        let mut layer_rects = Vec::new();
        for layer in layers {
            let src = rect(layer.source)?;
            let dst = rect(layer.destination)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                layer.texture.GetDesc(&mut desc);
            }
            if src.left < 0
                || src.top < 0
                || src.right > desc.Width as i32
                || src.bottom > desc.Height as i32
                || dst.left < 0
                || dst.top < 0
                || dst.right > full.right
                || dst.bottom > full.bottom
            {
                return Err(MediaError::InvalidConfig(
                    "video layer outside texture".into(),
                ));
            }
            views.push(self.input_view(layer.texture, layer.slice)?);
            layer_rects.push((src, dst));
        }
        unsafe {
            let owner = output
                .GetDevice()
                .map_err(|e| failure("query output device", e))?;
            if owner.as_raw() != self.device.as_raw() {
                return Err(MediaError::Unsupported("cross-device video blit".into()));
            }
            let okey = (output.as_raw() as usize, output_slice);
            if !self.outputs.contains_key(&okey) {
                if self.outputs.len() >= 4 {
                    self.outputs.clear();
                }
                let mut texture_desc = D3D11_TEXTURE2D_DESC::default();
                output.GetDesc(&mut texture_desc);
                let desc = if texture_desc.ArraySize > 1 {
                    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                        Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                            Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                                MipSlice: 0,
                                FirstArraySlice: output_slice,
                                ArraySize: 1,
                            },
                        },
                    }
                } else {
                    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                            Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                        },
                    }
                };
                let mut view = None;
                self.video_device
                    .CreateVideoProcessorOutputView(
                        output,
                        &self.enumerator,
                        &desc,
                        Some(&mut view),
                    )
                    .map_err(|e| failure("create video output view", e))?;
                self.outputs.insert(
                    okey,
                    view.ok_or_else(|| failure("create video output view", "empty view"))?,
                );
            }
            self.context
                .VideoProcessorSetOutputTargetRect(&self.processor, true, Some(&full));
            self.context
                .VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&source));
            self.context.VideoProcessorSetStreamDestRect(
                &self.processor,
                0,
                true,
                Some(&destination),
            );
            for (i, (src, dst)) in layer_rects.iter().enumerate() {
                let index = i as u32 + 1;
                self.context.VideoProcessorSetStreamFrameFormat(
                    &self.processor,
                    index,
                    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                );
                self.context.VideoProcessorSetStreamAutoProcessingMode(
                    &self.processor,
                    index,
                    false,
                );
                self.context.VideoProcessorSetStreamSourceRect(
                    &self.processor,
                    index,
                    true,
                    Some(src),
                );
                self.context.VideoProcessorSetStreamDestRect(
                    &self.processor,
                    index,
                    true,
                    Some(dst),
                );
                self.context
                    .VideoProcessorSetStreamAlpha(&self.processor, index, true, 1.0);
                if let Ok(context1) = self.context.cast::<ID3D11VideoContext1>() {
                    context1.VideoProcessorSetStreamColorSpace1(
                        &self.processor,
                        index,
                        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                    );
                }
            }
            let mut streams: Vec<_> = views
                .into_iter()
                .map(|view| D3D11_VIDEO_PROCESSOR_STREAM {
                    Enable: true.into(),
                    pInputSurface: ManuallyDrop::new(Some(view)),
                    ..Default::default()
                })
                .collect();
            let result =
                self.context
                    .VideoProcessorBlt(&self.processor, &self.outputs[&okey], 0, &streams);
            for stream in &mut streams {
                ManuallyDrop::drop(&mut stream.pInputSurface);
            }
            result.map_err(|e| failure("video processor blit", e))
        }
    }

    /// Release references to swap-chain buffers before ResizeBuffers.
    pub fn clear_views(&mut self) {
        self.inputs.clear();
        self.outputs.clear();
    }
}
