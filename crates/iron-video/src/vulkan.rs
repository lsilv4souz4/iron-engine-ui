//! The Vulkan side: a device opened with the YCbCr sampler (and, on Android,
//! the `AHardwareBuffer` import), and a pass that samples a YCbCr image
//! through it into an RGBA image that wgpu sees as an ordinary texture.
//!
//! Every `unsafe` block of the crate is here. The rules they rely on:
//! * every Vulkan object is created and destroyed on the device wgpu opened,
//!   while [`Engine`] holds a clone of that `wgpu::Device`;
//! * every object is created through a [`Guard`], which destroys it when the
//!   operation fails (on `Drop`), so an early return cannot leak; the guard is
//!   committed only when the objects have an owner (the engine, a pending frame);
//! * nothing is recorded into the caller's encoder before every fallible step
//!   is done, so a failure never leaves commands that name destroyed objects;
//! * commands go into a wgpu command encoder (`as_hal_mut`), so wgpu submits
//!   them in order with its own work on the same queue;
//! * the RGBA output is only ever *sampled* by wgpu, and the pass leaves it in
//!   `SHADER_READ_ONLY_OPTIMAL`, the layout wgpu expects for that use;
//! * a source frame and its descriptor set live until the queue reports the
//!   submission that used them as done;
//! * a wait for the GPU has a limit ([`WAIT`]): past it the call answers
//!   `Busy` and changes nothing. Objects the GPU may still use are never freed:
//!   when the engine is dropped and the GPU is still busy, they are handed to a
//!   thread that frees them after the GPU is done ([`Graveyard`]).

use crate::{Color, VideoError};
use ash::vk::{self, Handle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wgpu::hal::api::Vulkan;

const YCBCR: u8 = 1;
const HARDWARE_BUFFER: u8 = 2;

/// What each device opened by [`request_device`] can do, by the handle of its
/// `VkDevice`. The capability belongs to the device: a device that is not here
/// (opened by wgpu alone, or another way) has none. An entry of a device that
/// was dropped stays until its handle is opened again (a few bytes per device).
static DEVICES: Mutex<Vec<(u64, u8)>> = Mutex::new(Vec::new());

/// Why the last device opened by `request_device` lacks part of the sampler
/// path. Kept until the next `request_device`, so the caller can ask after it.
static REFUSAL: Mutex<Option<String>> = Mutex::new(None);

/// Longest a conversion or a resize waits for the GPU.
const WAIT: Duration = Duration::from_millis(100);
/// Longest `Drop` waits before handing the objects to the [`Graveyard`].
const DROP_WAIT: Duration = Duration::from_millis(200);

/// Records `reason` (the last one wins) without failing the open.
#[cfg(target_os = "android")]
fn note(reason: String) {
    if let Ok(mut slot) = REFUSAL.lock() {
        *slot = Some(reason);
    }
}

/// Records `reason` and gives back `None`: the device is then opened as usual.
fn refuse<T>(reason: impl Into<String>) -> Option<T> {
    if let Ok(mut slot) = REFUSAL.lock() {
        *slot = Some(reason.into());
    }
    None
}

/// The reason kept by the last `open_device` that did not give the sampler path.
pub(crate) fn refusal() -> Option<String> {
    REFUSAL.lock().ok().and_then(|slot| slot.clone())
}

/// The `VkDevice` handle of a wgpu device, if it is a Vulkan one.
fn handle_of(device: &wgpu::Device) -> Option<u64> {
    // SAFETY: the hal guard lives only for this expression; the handle is a
    // plain number.
    let hal = unsafe { device.as_hal::<Vulkan>() }?;
    Some(hal.raw_device().handle().as_raw())
}

/// Sets what `device` can do (`0` forgets it).
fn set_capability(device: &wgpu::Device, caps: u8) {
    let Some(handle) = handle_of(device) else {
        return;
    };
    if let Ok(mut list) = DEVICES.lock() {
        list.retain(|(h, _)| *h != handle);
        if caps != 0 {
            list.push((handle, caps));
        }
    }
}

/// A device opened without the sampler path: a handle reused from a dropped
/// device must not keep that device's capability.
pub(crate) fn forget_capability(device: &wgpu::Device) {
    set_capability(device, 0);
}

fn capability(device: &wgpu::Device) -> u8 {
    let Some(handle) = handle_of(device) else {
        return 0;
    };
    DEVICES.lock().ok().map_or(0, |list| {
        list.iter()
            .find(|(h, _)| *h == handle)
            .map_or(0, |(_, caps)| *caps)
    })
}

pub(crate) fn ycbcr_enabled(device: &wgpu::Device) -> bool {
    capability(device) & YCBCR != 0
}

pub(crate) fn hardware_buffer_enabled(device: &wgpu::Device) -> bool {
    capability(device) & HARDWARE_BUFFER != 0
}

#[cfg(target_os = "android")]
fn android_extensions() -> [&'static std::ffi::CStr; 2] {
    [
        ash::android::external_memory_android_hardware_buffer::NAME,
        ash::ext::queue_family_foreign::NAME,
    ]
}

/// Opens the device through wgpu-hal with the YCbCr sampler enabled (and the
/// hardware buffer import where the device has it). `None` when the adapter
/// is not Vulkan 1.1 with the sampler; the caller then opens it as usual.
pub(crate) fn open_device(
    adapter: &wgpu::Adapter,
    desc: &wgpu::DeviceDescriptor<'_>,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    // SAFETY: the hal adapter is only used inside this call, while `adapter`
    // keeps it alive.
    let Some(hal) = (unsafe { adapter.as_hal::<Vulkan>() }) else {
        return refuse("the adapter is not Vulkan (another graphics backend)");
    };
    let instance = hal.shared_instance().raw_instance();
    let physical = hal.raw_physical_device();
    // SAFETY: `physical` belongs to `instance`.
    let properties = unsafe { instance.get_physical_device_properties(physical) };
    if properties.api_version < vk::API_VERSION_1_1 {
        return refuse("the Vulkan driver is older than 1.1");
    }
    let mut ycbcr = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
    let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut ycbcr);
    // SAFETY: Vulkan 1.1 has the query; the chain lives on this frame.
    unsafe { instance.get_physical_device_features2(physical, &mut features) };
    if ycbcr.sampler_ycbcr_conversion == vk::FALSE {
        return refuse("the driver has no YCbCr sampler conversion");
    }
    #[cfg(target_os = "android")]
    let extra: Vec<&'static std::ffi::CStr> = {
        // SAFETY: `physical` belongs to `instance`.
        let available = match unsafe { instance.enumerate_device_extension_properties(physical) } {
            Ok(list) => list,
            Err(e) => {
                note(format!("could not list the device extensions: {e:?}"));
                Vec::new()
            }
        };
        let has = |name: &std::ffi::CStr| {
            available
                .iter()
                .any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == name))
        };
        let wanted = android_extensions();
        if wanted.iter().all(|n| has(n)) {
            wanted.to_vec()
        } else {
            note("the device lacks the AHardwareBuffer import extensions".into());
            Vec::new()
        }
    };
    #[cfg(not(target_os = "android"))]
    let extra: Vec<&'static std::ffi::CStr> = Vec::new();
    let import = !extra.is_empty();
    // The callback type wants this for any chain lifetime: a few bytes kept
    // per device opened (once per run, again after a device loss).
    let enable: &'static mut _ = Box::leak(Box::new(
        vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default().sampler_ycbcr_conversion(true),
    ));
    let callback = Box::new(
        |args: wgpu::hal::vulkan::CreateDeviceCallbackArgs<'_, '_, '_>| {
            for name in extra {
                if !args.extensions.contains(&name) {
                    args.extensions.push(name);
                }
            }
            // wgpu-hal does not chain this structure itself, so it appears once.
            let info = std::mem::take(args.create_info);
            *args.create_info = info.push_next(enable);
        },
    );
    // SAFETY: the features and limits are the caller's descriptor, which
    // wgpu validates again in `create_device_from_hal`; the callback only
    // adds extensions the device reported and one feature structure.
    let open = unsafe {
        hal.open_with_callback(
            desc.required_features,
            &desc.required_limits,
            &desc.memory_hints,
            Some(callback),
        )
    };
    let open = match open {
        Ok(open) => open,
        Err(e) => return refuse(format!("the driver refused to open the device: {e:?}")),
    };
    drop(hal);
    // SAFETY: `open` was just created from this adapter's hal adapter.
    let pair = match unsafe { adapter.create_device_from_hal(open, desc) } {
        Ok(pair) => pair,
        Err(e) => return refuse(format!("wgpu refused the device: {e}")),
    };
    set_capability(&pair.0, YCBCR | if import { HARDWARE_BUFFER } else { 0 });
    Some(pair)
}

/// Forgets why the last open did not give the sampler path (a new open starts).
pub(crate) fn forget_refusal() {
    if let Ok(mut slot) = REFUSAL.lock() {
        *slot = None;
    }
}

/// Format of a YCbCr source, which picks the conversion (one per format).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Source {
    pub format: vk::Format,
    /// Android external format (`format` is then `UNDEFINED`).
    pub external: u64,
    pub model: vk::SamplerYcbcrModelConversion,
    pub range: vk::SamplerYcbcrRange,
    pub x_offset: vk::ChromaLocation,
    pub y_offset: vk::ChromaLocation,
    pub components: ComponentKey,
    pub linear: bool,
}

/// `vk::ComponentMapping` without the lifetime noise, comparable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ComponentKey([i32; 4]);

impl ComponentKey {
    pub const IDENTITY: Self = Self([0; 4]);
    #[cfg(target_os = "android")]
    fn from(m: vk::ComponentMapping) -> Self {
        Self([m.r.as_raw(), m.g.as_raw(), m.b.as_raw(), m.a.as_raw()])
    }
    fn mapping(self) -> vk::ComponentMapping {
        let [r, g, b, a] = self.0.map(vk::ComponentSwizzle::from_raw);
        vk::ComponentMapping { r, g, b, a }
    }
}

pub(crate) fn model_of(color: Color) -> (vk::SamplerYcbcrModelConversion, vk::SamplerYcbcrRange) {
    let model = match color.matrix {
        iron_gpu_wgpu::video_yuv::Matrix::Bt601 => vk::SamplerYcbcrModelConversion::YCBCR_601,
        iron_gpu_wgpu::video_yuv::Matrix::Bt709 => vk::SamplerYcbcrModelConversion::YCBCR_709,
    };
    let range = if color.full_range {
        vk::SamplerYcbcrRange::ITU_FULL
    } else {
        vk::SamplerYcbcrRange::ITU_NARROW
    };
    (model, range)
}

/// Objects that depend on the source format.
struct Pass {
    source: Source,
    conversion: vk::SamplerYcbcrConversion,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
}

/// The RGBA image wgpu samples.
///
/// The view and framebuffer are owned by whoever holds the `Output` (the
/// engine, or the [`Guard`] of the call that made it); the image and its
/// memory go with the wgpu texture (its drop callback).
struct Output {
    size: (u32, u32),
    view: vk::ImageView,
    /// The image behind `texture` (owned by the texture, only named here).
    image: vk::Image,
    framebuffer: vk::Framebuffer,
    texture: wgpu::Texture,
}

/// A frame the GPU may still be reading.
struct Pending {
    done: Arc<AtomicBool>,
    registered: bool,
    pass: usize,
    set: vk::DescriptorSet,
    view: vk::ImageView,
    image: vk::Image,
    memory: vk::DeviceMemory,
    staging: Option<(vk::Buffer, vk::DeviceMemory)>,
    /// Keeps the decoder's buffer alive (Android).
    _keep: Option<Box<dyn std::any::Any + Send>>,
}

/// Most frames in flight; one more waits for the GPU.
const MAX_PENDING: u32 = 6;
/// Combined image sampler descriptors a YCbCr format may take (one per plane).
const PLANES: u32 = 3;

pub(crate) struct Engine {
    device: wgpu::Device,
    queue: wgpu::Queue,
    raw: ash::Device,
    instance: ash::Instance,
    physical: vk::PhysicalDevice,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    family: u32,
    render_pass: vk::RenderPass,
    vertex: vk::ShaderModule,
    fragment: vk::ShaderModule,
    passes: Vec<Pass>,
    output: Option<Output>,
    pending: Vec<Pending>,
    #[cfg(target_os = "android")]
    hardware_buffer: Option<ash::android::external_memory_android_hardware_buffer::Device>,
}

/// Test hooks (unit tests of this module only; they run one at a time).
#[cfg(test)]
pub(crate) mod hooks {
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize};
    /// Countdown to a forced failure at the next `gate` calls: `-1` is off,
    /// `0` fails the next gate, `n` lets `n` gates pass first.
    pub static FAIL_IN: AtomicI64 = AtomicI64::new(-1);
    /// Makes every bounded GPU wait report "busy" without waiting.
    pub static FORCE_BUSY: AtomicBool = AtomicBool::new(false);
    /// Keeps the [`Graveyard`](super::Graveyard) thread from freeing anything.
    pub static HOLD_GRAVEYARD: AtomicBool = AtomicBool::new(false);
    /// Vulkan objects of this module created and not yet destroyed.
    pub static LIVE: AtomicIsize = AtomicIsize::new(0);
}

/// A point where a test can force a failure; nothing in release builds.
#[cfg(test)]
fn gate(stage: &'static str) -> Result<(), VideoError> {
    use std::sync::atomic::Ordering::SeqCst;
    let n = hooks::FAIL_IN.load(SeqCst);
    if n < 0 {
        return Ok(());
    }
    hooks::FAIL_IN.store(n - 1, SeqCst);
    if n == 0 {
        return Err(VideoError::Vulkan(stage, -999));
    }
    Ok(())
}
#[cfg(not(test))]
#[inline(always)]
fn gate(_stage: &'static str) -> Result<(), VideoError> {
    Ok(())
}

#[cfg(test)]
fn born() {
    hooks::LIVE.fetch_add(1, Ordering::SeqCst);
}
#[cfg(not(test))]
#[inline(always)]
fn born() {}

#[cfg(test)]
fn died() {
    hooks::LIVE.fetch_sub(1, Ordering::SeqCst);
}
#[cfg(not(test))]
#[inline(always)]
fn died() {}

fn vk_err(stage: &'static str) -> impl Fn(vk::Result) -> VideoError {
    move |e| VideoError::Vulkan(stage, e.as_raw())
}

/// Waits for the GPU to finish what was submitted, for at most `limit`.
/// `Busy` when it did not: the caller changes nothing and tries again later.
fn wait(device: &wgpu::Device, limit: Duration) -> Result<(), VideoError> {
    #[cfg(test)]
    if hooks::FORCE_BUSY.load(Ordering::SeqCst) {
        return Err(VideoError::Busy);
    }
    match device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(limit),
    }) {
        Ok(_) => Ok(()),
        Err(wgpu::PollError::Timeout) => Err(VideoError::Busy),
        Err(_) => Err(VideoError::Vulkan("wait for the GPU", 0)),
    }
}

/// A Vulkan object this module owns, whatever its type.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Obj {
    RenderPass(vk::RenderPass),
    Shader(vk::ShaderModule),
    Conversion(vk::SamplerYcbcrConversion),
    Sampler(vk::Sampler),
    SetLayout(vk::DescriptorSetLayout),
    PipelineLayout(vk::PipelineLayout),
    Pipeline(vk::Pipeline),
    Pool(vk::DescriptorPool),
    Image(vk::Image),
    Memory(vk::DeviceMemory),
    View(vk::ImageView),
    Framebuffer(vk::Framebuffer),
    Buffer(vk::Buffer),
    /// A descriptor set and the pool it came from.
    Set(vk::DescriptorPool, vk::DescriptorSet),
}

macro_rules! into_obj {
    ($($ty:ty => $variant:ident),* $(,)?) => {
        $(impl From<$ty> for Obj {
            fn from(handle: $ty) -> Self {
                Obj::$variant(handle)
            }
        })*
    };
}
into_obj! {
    vk::RenderPass => RenderPass,
    vk::ShaderModule => Shader,
    vk::SamplerYcbcrConversion => Conversion,
    vk::Sampler => Sampler,
    vk::DescriptorSetLayout => SetLayout,
    vk::PipelineLayout => PipelineLayout,
    vk::Pipeline => Pipeline,
    vk::DescriptorPool => Pool,
    vk::Image => Image,
    vk::DeviceMemory => Memory,
    vk::ImageView => View,
    vk::Framebuffer => Framebuffer,
    vk::Buffer => Buffer,
}

/// A descriptor set with its pool, so the guard can free it.
#[derive(Clone, Copy)]
struct PoolSet(vk::DescriptorPool, vk::DescriptorSet);

impl From<PoolSet> for Obj {
    fn from(set: PoolSet) -> Self {
        Obj::Set(set.0, set.1)
    }
}

/// Destroys one object.
///
/// # Safety
/// `obj` was created on `raw` and is not destroyed twice; no GPU work uses it.
unsafe fn destroy(raw: &ash::Device, obj: Obj) {
    died();
    // SAFETY: guaranteed by the caller.
    unsafe {
        match obj {
            Obj::RenderPass(h) => raw.destroy_render_pass(h, None),
            Obj::Shader(h) => raw.destroy_shader_module(h, None),
            Obj::Conversion(h) => raw.destroy_sampler_ycbcr_conversion(h, None),
            Obj::Sampler(h) => raw.destroy_sampler(h, None),
            Obj::SetLayout(h) => raw.destroy_descriptor_set_layout(h, None),
            Obj::PipelineLayout(h) => raw.destroy_pipeline_layout(h, None),
            Obj::Pipeline(h) => raw.destroy_pipeline(h, None),
            Obj::Pool(h) => raw.destroy_descriptor_pool(h, None),
            Obj::Image(h) => raw.destroy_image(h, None),
            Obj::Memory(h) => raw.free_memory(h, None),
            Obj::View(h) => raw.destroy_image_view(h, None),
            Obj::Framebuffer(h) => raw.destroy_framebuffer(h, None),
            Obj::Buffer(h) => raw.destroy_buffer(h, None),
            Obj::Set(pool, set) => {
                let _ = raw.free_descriptor_sets(pool, &[set]);
            }
        }
    }
}

/// Owns the Vulkan objects an operation has made so far and destroys them,
/// newest first, when it is dropped. Every object is created through
/// [`make`](Self::make), which registers it at once, so a `?` after the
/// creation cannot leak it. [`commit`](Self::commit) hands the objects over
/// to their long-term owner once the operation cannot fail any more.
///
/// The objects are destroyed without waiting: the guard may only hold objects
/// that no submitted GPU work uses (the operation records into the caller's
/// encoder only after its last fallible step).
struct Guard {
    raw: ash::Device,
    items: Vec<Obj>,
}

impl Guard {
    fn new(raw: &ash::Device) -> Self {
        Self {
            raw: raw.clone(),
            items: Vec::new(),
        }
    }

    /// Creates an object with `create` and keeps it until `commit`.
    fn make<T: Copy + Into<Obj>>(
        &mut self,
        stage: &'static str,
        create: impl FnOnce(&ash::Device) -> Result<T, vk::Result>,
    ) -> Result<T, VideoError> {
        gate(stage)?;
        let handle = create(&self.raw).map_err(vk_err(stage))?;
        born();
        self.items.push(handle.into());
        Ok(handle)
    }

    /// Gives `obj` to another owner (it is not destroyed by the guard).
    fn disown(&mut self, obj: impl Into<Obj>) {
        let obj = obj.into();
        if let Some(i) = self.items.iter().position(|o| *o == obj) {
            self.items.remove(i);
        }
    }

    /// The operation succeeded: the objects now belong to their new owner.
    fn commit(mut self) {
        self.items.clear();
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        while let Some(obj) = self.items.pop() {
            // SAFETY: the guard holds only objects of an operation that failed
            // before recording any GPU work with them, each once.
            unsafe { destroy(&self.raw, obj) };
        }
    }
}

impl Engine {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self, VideoError> {
        if !ycbcr_enabled(device) {
            return Err(VideoError::Unsupported);
        }
        let (raw, instance, physical, family) = {
            // SAFETY: the handles are cloned out of the guard; the engine
            // keeps a clone of `device`, so they stay valid for its life.
            let hal = unsafe { device.as_hal::<Vulkan>() }.ok_or(VideoError::Unsupported)?;
            (
                hal.raw_device().clone(),
                hal.shared_instance().raw_instance().clone(),
                hal.raw_physical_device(),
                hal.queue_family_index(),
            )
        };
        let mut g = Guard::new(&raw);
        let attachment = vk::AttachmentDescription::default()
            .format(vk::Format::R8G8B8A8_UNORM)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .final_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        let color = [vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpass = [vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&color)];
        let attachments = [attachment];
        let info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpass);
        // SAFETY: valid create info on this device.
        let render_pass = g.make("render pass", |d| unsafe {
            d.create_render_pass(&info, None)
        })?;
        let vs = crate::spirv::vertex();
        let fs = crate::spirv::fragment();
        // SAFETY: the words are complete SPIR-V modules (see `spirv`).
        let vertex = g.make("vertex shader", |d| unsafe {
            d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&vs), None)
        })?;
        // SAFETY: as above.
        let fragment = g.make("fragment shader", |d| unsafe {
            d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&fs), None)
        })?;
        #[cfg(target_os = "android")]
        let hardware_buffer = hardware_buffer_enabled(device).then(|| {
            ash::android::external_memory_android_hardware_buffer::Device::new(&instance, &raw)
        });
        // Nothing can fail from here: the engine owns the objects.
        g.commit();
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            raw,
            instance,
            physical,
            family,
            render_pass,
            vertex,
            fragment,
            passes: Vec::new(),
            output: None,
            pending: Vec::new(),
            #[cfg(target_os = "android")]
            hardware_buffer,
        })
    }

    pub(crate) fn texture(&self) -> Option<&wgpu::Texture> {
        self.output.as_ref().map(|o| &o.texture)
    }

    fn memory_type(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Option<u32> {
        // SAFETY: `physical` belongs to `instance`.
        let props = unsafe {
            self.instance
                .get_physical_device_memory_properties(self.physical)
        };
        props
            .memory_types_as_slice()
            .iter()
            .enumerate()
            .find(|(i, t)| bits & (1 << i) != 0 && t.property_flags.contains(flags))
            .map(|(i, _)| i as u32)
    }

    fn allocate(
        &self,
        g: &mut Guard,
        requirements: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory, VideoError> {
        let index = self
            .memory_type(requirements.memory_type_bits, flags)
            .ok_or(VideoError::Vulkan("memory type", 0))?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(index);
        // SAFETY: valid allocate info on this device.
        g.make("allocate", |d| unsafe { d.allocate_memory(&info, None) })
    }

    /// Frees the frames the GPU finished and lets the queue report the ones
    /// submitted since the last call. With [`MAX_PENDING`] frames in flight it
    /// waits for the GPU for at most [`WAIT`]: `Busy` when that was not enough
    /// (nothing is changed; the next call tries again).
    fn collect(&mut self) -> Result<(), VideoError> {
        self.retire_done();
        for p in self.pending.iter_mut().filter(|p| !p.registered) {
            let done = p.done.clone();
            self.queue
                .on_submitted_work_done(move || done.store(true, Ordering::Release));
            p.registered = true;
        }
        if self.pending.len() as u32 >= MAX_PENDING {
            wait(&self.device, WAIT)?;
            self.retire_done();
            if self.pending.len() as u32 >= MAX_PENDING {
                return Err(VideoError::Busy);
            }
        }
        Ok(())
    }

    /// Frees the pending frames the queue reported done.
    fn retire_done(&mut self) {
        let raw = &self.raw;
        let passes = &self.passes;
        self.pending.retain(|p| {
            if !p.done.load(Ordering::Acquire) {
                return true;
            }
            // SAFETY: the queue reported the submission that used them done.
            unsafe { destroy_pending(raw, passes, p) };
            false
        });
    }

    fn pass_for(&mut self, source: Source) -> Result<usize, VideoError> {
        if let Some(i) = self.passes.iter().position(|p| p.source == source) {
            return Ok(i);
        }
        let mut g = Guard::new(&self.raw);
        let filter = if source.linear {
            vk::Filter::LINEAR
        } else {
            vk::Filter::NEAREST
        };
        #[cfg(target_os = "android")]
        let mut external = vk::ExternalFormatANDROID::default().external_format(source.external);
        let info = vk::SamplerYcbcrConversionCreateInfo::default()
            .format(source.format)
            .ycbcr_model(source.model)
            .ycbcr_range(source.range)
            .components(source.components.mapping())
            .x_chroma_offset(source.x_offset)
            .y_chroma_offset(source.y_offset)
            .chroma_filter(filter);
        #[cfg(target_os = "android")]
        let info = if source.external != 0 {
            info.push_next(&mut external)
        } else {
            info
        };
        // SAFETY: valid create info; the sampler feature is enabled.
        let conversion = g.make("ycbcr conversion", |d| unsafe {
            d.create_sampler_ycbcr_conversion(&info, None)
        })?;
        let mut conversion_info = vk::SamplerYcbcrConversionInfo::default().conversion(conversion);
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(filter)
            .min_filter(filter)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .push_next(&mut conversion_info);
        // SAFETY: valid create info with the conversion above.
        let sampler = g.make("sampler", |d| unsafe {
            d.create_sampler(&sampler_info, None)
        })?;
        let samplers = [sampler];
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .immutable_samplers(&samplers)];
        // SAFETY: valid create info; YCbCr samplers must be immutable.
        let set_layout = g.make("set layout", |d| unsafe {
            d.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding),
                None,
            )
        })?;
        let layouts = [set_layout];
        // SAFETY: valid create info.
        let layout = g.make("pipeline layout", |d| unsafe {
            d.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts),
                None,
            )
        })?;
        let pipeline = self.pipeline(&mut g, layout)?;
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count((MAX_PENDING + 1) * PLANES)];
        // SAFETY: valid create info.
        let pool = g.make("descriptor pool", |d| unsafe {
            d.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                    .max_sets(MAX_PENDING + 1)
                    .pool_sizes(&sizes),
                None,
            )
        })?;
        self.passes.push(Pass {
            source,
            conversion,
            sampler,
            set_layout,
            layout,
            pipeline,
            pool,
        });
        // The engine owns the objects now.
        g.commit();
        Ok(self.passes.len() - 1)
    }

    fn pipeline(
        &self,
        g: &mut Guard,
        layout: vk::PipelineLayout,
    ) -> Result<vk::Pipeline, VideoError> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.vertex)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.fragment)
                .name(c"main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_attachment = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachment);
        let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(layout)
            .render_pass(self.render_pass)
            .subpass(0)];
        // SAFETY: valid create info; modules, layout and render pass live.
        g.make("pipeline", |d| unsafe {
            d.create_graphics_pipelines(vk::PipelineCache::null(), &info, None)
                .map_err(|(_, e)| e)
                .and_then(|made| made.first().copied().ok_or(vk::Result::ERROR_UNKNOWN))
        })
    }

    /// The output a frame of `width × height` goes into: `None` when the
    /// current one already has that size, otherwise a new one that is *not*
    /// stored yet (the caller stores it with [`seal`](Self::seal) once the
    /// conversion is recorded, so a failure leaves the previous frame valid).
    ///
    /// A new size waits (at most [`WAIT`]) for the frames in flight, which
    /// read the old output; `Busy` when they did not finish, before anything
    /// was created.
    fn prepare_output(
        &self,
        g: &mut Guard,
        width: u32,
        height: u32,
    ) -> Result<Option<Output>, VideoError> {
        if self
            .output
            .as_ref()
            .is_some_and(|o| o.size == (width, height))
        {
            return Ok(None);
        }
        if self.output.is_some() {
            wait(&self.device, WAIT)?;
        }
        self.make_output(g, width, height).map(Some)
    }

    /// Builds an RGBA output; its view and framebuffer stay in `g` until the
    /// operation commits.
    fn make_output(&self, g: &mut Guard, width: u32, height: u32) -> Result<Output, VideoError> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: valid create info.
        let image = g.make("image", |d| unsafe { d.create_image(&info, None) })?;
        // SAFETY: `image` was just created.
        let requirements = unsafe { self.raw.get_image_memory_requirements(image) };
        let memory = self.allocate(g, requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        gate("bind")?;
        // SAFETY: memory from this image's requirements.
        unsafe { self.raw.bind_image_memory(image, memory, 0) }.map_err(vk_err("bind"))?;
        let view = color_view(g, image)?;
        let views = [view];
        // SAFETY: valid create info with a view of the image.
        let framebuffer = g.make("framebuffer", |d| unsafe {
            d.create_framebuffer(
                &vk::FramebufferCreateInfo::default()
                    .render_pass(self.render_pass)
                    .attachments(&views)
                    .width(width)
                    .height(height)
                    .layers(1),
                None,
            )
        })?;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let hal_device =
            // SAFETY: only used to wrap the image, while `self.device` lives.
            unsafe { self.device.as_hal::<Vulkan>() }.ok_or(VideoError::Unsupported)?;
        let owner = self.raw.clone();
        let drop_callback: wgpu::hal::DropCallback = Box::new(move || {
            // SAFETY: wgpu calls this once, after the GPU is done with the
            // texture; nothing else frees these (the guard lets go of them
            // right after the texture exists).
            unsafe {
                destroy(&owner, Obj::Image(image));
                destroy(&owner, Obj::Memory(memory));
            }
        });
        // SAFETY: `image` is a 2D RGBA8 image with one level and layer,
        // matching the descriptor; wgpu does not own its memory.
        let texture = unsafe {
            hal_device.texture_from_raw(
                image,
                &wgpu::hal::TextureDescriptor {
                    label: Some("video frame"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUses::RESOURCE,
                    memory_flags: wgpu::hal::MemoryFlags::empty(),
                    view_formats: Vec::new(),
                },
                Some(drop_callback),
                wgpu::hal::vulkan::TextureMemory::External,
            )
        };
        drop(hal_device);
        // SAFETY: the hal texture belongs to this device; it starts as
        // RESOURCE because the first conversion (before any use by wgpu)
        // leaves it in SHADER_READ_ONLY_OPTIMAL.
        let texture = unsafe {
            self.device.create_texture_from_hal::<Vulkan>(
                texture,
                &wgpu::TextureDescriptor {
                    label: Some("video frame"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::TextureUses::RESOURCE,
            )
        };
        // The texture frees the image and memory now (its drop callback).
        g.disown(image);
        g.disown(memory);
        Ok(Output {
            size: (width, height),
            view,
            image,
            framebuffer,
            texture,
        })
    }

    /// Records the conversion of `p` into `output`.
    fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        output: &Output,
        p: &Pending,
        source_barrier: Option<vk::ImageMemoryBarrier<'static>>,
    ) -> Result<(), VideoError> {
        let Some(pass) = self.passes.get(p.pass) else {
            return Err(VideoError::Unsupported);
        };
        let raw = &self.raw;
        let (width, height) = output.size;
        let image = output.image;
        let whole = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let to_target = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::SHADER_READ)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(whole);
        let to_sampled = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(whole);
        let recorded = {
            // SAFETY: the closure records into wgpu's open command buffer,
            // outside any wgpu pass; every handle used lives at least until
            // the submission is done (see the module rules).
            unsafe {
                encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                    let Some(encoder) = encoder else {
                        return false;
                    };
                    let cb = encoder.raw_handle();
                    let mut first = vec![to_target];
                    if let Some(b) = source_barrier {
                        first.push(b);
                    }
                    raw.cmd_pipeline_barrier(
                        cb,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                            | vk::PipelineStageFlags::FRAGMENT_SHADER,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &first,
                    );
                    let area = vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D { width, height },
                    };
                    raw.cmd_begin_render_pass(
                        cb,
                        &vk::RenderPassBeginInfo::default()
                            .render_pass(self.render_pass)
                            .framebuffer(output.framebuffer)
                            .render_area(area),
                        vk::SubpassContents::INLINE,
                    );
                    raw.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pass.pipeline);
                    raw.cmd_set_viewport(
                        cb,
                        0,
                        &[vk::Viewport {
                            x: 0.0,
                            y: 0.0,
                            width: width as f32,
                            height: height as f32,
                            min_depth: 0.0,
                            max_depth: 1.0,
                        }],
                    );
                    raw.cmd_set_scissor(cb, 0, &[area]);
                    raw.cmd_bind_descriptor_sets(
                        cb,
                        vk::PipelineBindPoint::GRAPHICS,
                        pass.layout,
                        0,
                        &[p.set],
                        &[],
                    );
                    raw.cmd_draw(cb, 3, 1, 0, 0);
                    raw.cmd_end_render_pass(cb);
                    raw.cmd_pipeline_barrier(
                        cb,
                        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        vk::PipelineStageFlags::ALL_COMMANDS,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &[to_sampled],
                    );
                    true
                })
            }
        };
        if recorded {
            Ok(())
        } else {
            Err(VideoError::Unsupported)
        }
    }

    /// Descriptor set of `pass` pointing at `view`.
    fn descriptor(
        &self,
        g: &mut Guard,
        pass: usize,
        view: vk::ImageView,
    ) -> Result<vk::DescriptorSet, VideoError> {
        let pass = self.passes.get(pass).ok_or(VideoError::Unsupported)?;
        let layouts = [pass.set_layout];
        let pool = pass.pool;
        // SAFETY: valid allocate info from this pass's pool.
        let set = g
            .make("descriptor set", |d| unsafe {
                d.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .and_then(|sets| sets.first().copied().ok_or(vk::Result::ERROR_UNKNOWN))
                .map(|set| PoolSet(pool, set))
            })?
            .1;
        let image = [vk::DescriptorImageInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image)];
        // SAFETY: the set is new and no command uses it yet.
        unsafe { self.raw.update_descriptor_sets(&write, &[]) };
        Ok(set)
    }

    /// View of a YCbCr image through the pass's conversion.
    fn ycbcr_view(
        &self,
        g: &mut Guard,
        pass: usize,
        image: vk::Image,
    ) -> Result<vk::ImageView, VideoError> {
        let pass = self.passes.get(pass).ok_or(VideoError::Unsupported)?;
        let mut conversion = vk::SamplerYcbcrConversionInfo::default().conversion(pass.conversion);
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(pass.source.format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            })
            .push_next(&mut conversion);
        // SAFETY: valid create info; the conversion matches the image format.
        g.make("ycbcr view", |d| unsafe {
            d.create_image_view(&info, None)
        })
    }

    /// Makes the view and the descriptor set of the source image of `p`.
    fn views(&self, g: &mut Guard, p: &mut Pending) -> Result<(), VideoError> {
        p.view = self.ycbcr_view(g, p.pass, p.image)?;
        p.set = self.descriptor(g, p.pass, p.view)?;
        Ok(())
    }

    /// The last step of a conversion: records it, hands the objects of `g` to
    /// their owners (`p` to the pending list, the new output to the engine)
    /// and only then replaces the previous output. Nothing after the record
    /// can fail, so an error leaves the engine as it was and `g` frees the
    /// objects of the call.
    fn seal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        g: Guard,
        candidate: Option<Output>,
        p: Pending,
        source_barrier: Option<vk::ImageMemoryBarrier<'static>>,
    ) -> Result<&wgpu::Texture, VideoError> {
        let output = candidate
            .as_ref()
            .or(self.output.as_ref())
            .ok_or(VideoError::Unsupported)?;
        self.record(encoder, output, &p, source_barrier)?;
        g.commit();
        if let Some(new) = candidate {
            if let Some(old) = self.output.replace(new) {
                // SAFETY: `prepare_output` waited for the GPU before the new
                // output was made, and nothing has used the old one since.
                unsafe { destroy_output(&self.raw, old) };
            }
        }
        self.pending.push(p);
        self.texture().ok_or(VideoError::Unsupported)
    }

    /// Uploads NV12 planes into a YCbCr image and converts it: the desktop
    /// and test path, the same pass as the hardware buffer one.
    pub(crate) fn convert_nv12(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &crate::Nv12<'_>,
    ) -> Result<&wgpu::Texture, VideoError> {
        let (w, h) = (frame.width, frame.height);
        if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 {
            return Err(VideoError::BadFrame);
        }
        // Checked: a pixel count that does not fit in a u32 is a bad frame,
        // not a panic (debug) or a wrapped size (release).
        let luma = w.checked_mul(h).ok_or(VideoError::BadFrame)? as usize;
        let chroma = luma / 2;
        if frame.y.len() < luma || frame.uv.len() < chroma {
            return Err(VideoError::BadFrame);
        }
        self.collect()?;
        let format = vk::Format::G8_B8R8_2PLANE_420_UNORM;
        // SAFETY: `physical` belongs to `instance`.
        let features = unsafe {
            self.instance
                .get_physical_device_format_properties(self.physical, format)
        }
        .optimal_tiling_features;
        if !features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER)
            && !features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE)
        {
            return Err(VideoError::Unsupported);
        }
        let (model, range) = model_of(frame.color);
        // H.264/HEVC chroma sits on the even column (cosited) and between two
        // rows (midpoint), like `ChromaSiting::Left` in iron-video-yuv. If the
        // format lacks one of the two features, it falls back to the other.
        let midpoint = features.contains(vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES);
        let cosited = features.contains(vk::FormatFeatureFlags::COSITED_CHROMA_SAMPLES);
        let x_offset = if cosited || !midpoint {
            vk::ChromaLocation::COSITED_EVEN
        } else {
            vk::ChromaLocation::MIDPOINT
        };
        let y_offset = if midpoint {
            vk::ChromaLocation::MIDPOINT
        } else {
            vk::ChromaLocation::COSITED_EVEN
        };
        let pass = self.pass_for(Source {
            format,
            external: 0,
            model,
            range,
            x_offset,
            y_offset,
            components: ComponentKey::IDENTITY,
            linear: features
                .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER),
        })?;
        let mut g = Guard::new(&self.raw);
        let candidate = self.prepare_output(&mut g, w, h)?;
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: valid create info.
        let image = g.make("nv12 image", |d| unsafe { d.create_image(&info, None) })?;
        let mut p = Pending {
            done: Arc::new(AtomicBool::new(false)),
            registered: false,
            pass,
            set: vk::DescriptorSet::null(),
            view: vk::ImageView::null(),
            image,
            memory: vk::DeviceMemory::null(),
            staging: None,
            _keep: None,
        };
        // Every step that can fail comes first; the encoder is written to
        // only after them (see the module rules).
        self.stage_planes(&mut g, &mut p, frame, luma, chroma)?;
        self.views(&mut g, &mut p)?;
        self.record_upload(encoder, &p, frame, luma)?;
        self.seal(encoder, g, candidate, p, None)
    }

    /// Allocates the source image's memory and a staging buffer with the planes.
    fn stage_planes(
        &self,
        g: &mut Guard,
        p: &mut Pending,
        frame: &crate::Nv12<'_>,
        luma: usize,
        chroma: usize,
    ) -> Result<(), VideoError> {
        // SAFETY: `p.image` was just created.
        let requirements = unsafe { self.raw.get_image_memory_requirements(p.image) };
        p.memory = self.allocate(g, requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        gate("bind")?;
        // SAFETY: memory from the image's requirements.
        unsafe { self.raw.bind_image_memory(p.image, p.memory, 0) }.map_err(vk_err("bind"))?;
        let size = (luma + chroma) as u64;
        // SAFETY: valid create info.
        let buffer = g.make("staging", |d| unsafe {
            d.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::TRANSFER_SRC)
                    .sharing_mode(vk::SharingMode::EXCLUSIVE),
                None,
            )
        })?;
        // SAFETY: `buffer` was just created.
        let requirements = unsafe { self.raw.get_buffer_memory_requirements(buffer) };
        let memory = self.allocate(
            g,
            requirements,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        p.staging = Some((buffer, memory));
        gate("map")?;
        // SAFETY: host-visible coherent memory of at least `size` bytes,
        // mapped only here; the copies stay inside it.
        unsafe {
            self.raw
                .bind_buffer_memory(buffer, memory, 0)
                .map_err(vk_err("bind"))?;
            let ptr = self
                .raw
                .map_memory(memory, 0, size, vk::MemoryMapFlags::empty())
                .map_err(vk_err("map"))?
                .cast::<u8>();
            std::ptr::copy_nonoverlapping(frame.y.as_ptr(), ptr, luma);
            std::ptr::copy_nonoverlapping(frame.uv.as_ptr(), ptr.add(luma), chroma);
            self.raw.unmap_memory(memory);
        }
        Ok(())
    }

    /// Records the copy of the staged planes into the source image. Fails
    /// (`Unsupported`) only when the encoder is not a Vulkan one, and then
    /// nothing was written to it.
    fn record_upload(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        p: &Pending,
        frame: &crate::Nv12<'_>,
        luma: usize,
    ) -> Result<(), VideoError> {
        let (buffer, _) = p.staging.ok_or(VideoError::Unsupported)?;
        let (w, h) = (frame.width, frame.height);
        let plane = |aspect, offset, width, height| vk::BufferImageCopy {
            buffer_offset: offset,
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: vk::ImageSubresourceLayers {
                aspect_mask: aspect,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            },
            image_offset: vk::Offset3D::default(),
            image_extent: vk::Extent3D {
                width,
                height,
                depth: 1,
            },
        };
        let regions = [
            plane(vk::ImageAspectFlags::PLANE_0, 0, w, h),
            plane(vk::ImageAspectFlags::PLANE_1, luma as u64, w / 2, h / 2),
        ];
        let range = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let to_copy = vk::ImageMemoryBarrier::default()
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(p.image)
            .subresource_range(range);
        let to_read = vk::ImageMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(p.image)
            .subresource_range(range);
        let raw = &self.raw;
        let image = p.image;
        // SAFETY: records into wgpu's open command buffer, outside any pass;
        // the image and buffer live until the submission is done.
        let recorded = unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                let Some(encoder) = encoder else {
                    return false;
                };
                let cb = encoder.raw_handle();
                raw.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_copy],
                );
                raw.cmd_copy_buffer_to_image(
                    cb,
                    buffer,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &regions,
                );
                raw.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_read],
                );
                true
            })
        };
        if recorded {
            Ok(())
        } else {
            Err(VideoError::Unsupported)
        }
    }

    /// Imports a decoder buffer and converts it, without any copy.
    #[cfg(target_os = "android")]
    pub(crate) fn import(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &ndk::hardware_buffer::HardwareBuffer,
        color: Option<Color>,
    ) -> Result<&wgpu::Texture, VideoError> {
        self.collect()?;
        let Some(ext) = &self.hardware_buffer else {
            return Err(VideoError::Unsupported);
        };
        let ahb = buffer.as_ptr().cast::<vk::AHardwareBuffer>();
        let mut format_props = vk::AndroidHardwareBufferFormatPropertiesANDROID::default();
        let mut props =
            vk::AndroidHardwareBufferPropertiesANDROID::default().push_next(&mut format_props);
        // SAFETY: `ahb` is a live buffer (borrowed for this call).
        unsafe { ext.get_android_hardware_buffer_properties(ahb, &mut props) }
            .map_err(vk_err("buffer properties"))?;
        let (allocation, memory_bits) = (props.allocation_size, props.memory_type_bits);
        let (model, range) = match color {
            Some(c) => model_of(c),
            None => (
                format_props.suggested_ycbcr_model,
                format_props.suggested_ycbcr_range,
            ),
        };
        let features = format_props.format_features;
        let source = Source {
            format: format_props.format,
            external: if format_props.format == vk::Format::UNDEFINED {
                format_props.external_format
            } else {
                0
            },
            model,
            range,
            x_offset: format_props.suggested_x_chroma_offset,
            y_offset: format_props.suggested_y_chroma_offset,
            components: ComponentKey::from(format_props.sampler_ycbcr_conversion_components),
            linear: features
                .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER),
        };
        let desc = buffer.describe();
        let pass = self.pass_for(source)?;
        let mut g = Guard::new(&self.raw);
        let candidate = self.prepare_output(&mut g, desc.width, desc.height)?;
        let mut external_info = vk::ExternalMemoryImageCreateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::ANDROID_HARDWARE_BUFFER_ANDROID);
        let mut external_format =
            vk::ExternalFormatANDROID::default().external_format(source.external);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(source.format)
            .extent(vk::Extent3D {
                width: desc.width,
                height: desc.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .push_next(&mut external_info)
            .push_next(&mut external_format);
        // SAFETY: valid create info for an imported Android buffer.
        let image = g.make("import image", |d| unsafe { d.create_image(&info, None) })?;
        let mut p = Pending {
            done: Arc::new(AtomicBool::new(false)),
            registered: false,
            pass,
            set: vk::DescriptorSet::null(),
            view: vk::ImageView::null(),
            image,
            memory: vk::DeviceMemory::null(),
            staging: None,
            _keep: Some(Box::new(SendBuffer(buffer.acquire()))),
        };
        let index = self
            .memory_type(memory_bits, vk::MemoryPropertyFlags::empty())
            .ok_or(VideoError::Vulkan("memory type", 0))?;
        let mut import = vk::ImportAndroidHardwareBufferInfoANDROID::default().buffer(ahb);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(allocation)
            .memory_type_index(index)
            .push_next(&mut import)
            .push_next(&mut dedicated);
        // SAFETY: imports the buffer's memory for `image` (dedicated); the
        // buffer stays acquired in `p` until the GPU is done.
        p.memory = g.make("import memory", |d| unsafe {
            d.allocate_memory(&alloc, None)
        })?;
        // SAFETY: the memory was allocated for this image just above.
        unsafe { self.raw.bind_image_memory(image, p.memory, 0) }
            .map_err(vk_err("import memory"))?;
        let acquire = vk::ImageMemoryBarrier::default()
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_FOREIGN_EXT)
            .dst_queue_family_index(self.family)
            .image(image)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        self.views(&mut g, &mut p)?;
        self.seal(encoder, g, candidate, p, Some(acquire))
    }
}

/// The decoder's buffer reference, kept until the GPU is done with it.
#[cfg(target_os = "android")]
struct SendBuffer(#[allow(dead_code)] ndk::hardware_buffer::HardwareBufferRef);
// SAFETY: an AHardwareBuffer reference is a refcounted handle the NDK lets
// any thread release.
#[cfg(target_os = "android")]
unsafe impl Send for SendBuffer {}

fn color_view(g: &mut Guard, image: vk::Image) -> Result<vk::ImageView, VideoError> {
    let info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(vk::Format::R8G8B8A8_UNORM)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        });
    // SAFETY: valid create info for an RGBA8 image.
    g.make("view", |d| unsafe { d.create_image_view(&info, None) })
}

/// Frees what a finished frame held.
///
/// # Safety
/// No pending GPU work may use the objects of `p`, and they are not freed twice.
unsafe fn destroy_pending(raw: &ash::Device, passes: &[Pass], p: &Pending) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if let Some(pass) = passes.get(p.pass) {
            destroy(raw, Obj::Set(pass.pool, p.set));
        }
        destroy(raw, Obj::View(p.view));
        destroy(raw, Obj::Image(p.image));
        destroy(raw, Obj::Memory(p.memory));
        if let Some((buffer, memory)) = p.staging {
            destroy(raw, Obj::Buffer(buffer));
            destroy(raw, Obj::Memory(memory));
        }
    }
}

/// Frees the framebuffer and view of an output (the image and memory go with
/// the texture, which drops here).
///
/// # Safety
/// No pending GPU work may use the output's framebuffer or view.
unsafe fn destroy_output(raw: &ash::Device, output: Output) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        destroy(raw, Obj::Framebuffer(output.framebuffer));
        destroy(raw, Obj::View(output.view));
    }
}

/// Everything an [`Engine`] owned, taken out of it so it can be freed after
/// the GPU is done, on the dropping thread or on a thread of its own.
struct Graveyard {
    device: wgpu::Device,
    raw: ash::Device,
    render_pass: vk::RenderPass,
    vertex: vk::ShaderModule,
    fragment: vk::ShaderModule,
    passes: Vec<Pass>,
    output: Option<Output>,
    pending: Vec<Pending>,
}

impl Graveyard {
    /// Frees every object.
    ///
    /// # Safety
    /// The GPU must be done with all of them.
    unsafe fn free(mut self) {
        // SAFETY: guaranteed by the caller; each object is freed once.
        unsafe {
            for p in &self.pending {
                destroy_pending(&self.raw, &self.passes, p);
            }
            if let Some(o) = self.output.take() {
                destroy_output(&self.raw, o);
            }
            for pass in self.passes.drain(..) {
                destroy(&self.raw, Obj::Pool(pass.pool));
                destroy(&self.raw, Obj::Pipeline(pass.pipeline));
                destroy(&self.raw, Obj::PipelineLayout(pass.layout));
                destroy(&self.raw, Obj::SetLayout(pass.set_layout));
                destroy(&self.raw, Obj::Sampler(pass.sampler));
                destroy(&self.raw, Obj::Conversion(pass.conversion));
            }
            destroy(&self.raw, Obj::Shader(self.vertex));
            destroy(&self.raw, Obj::Shader(self.fragment));
            destroy(&self.raw, Obj::RenderPass(self.render_pass));
        }
    }

    /// The GPU is still busy: a thread of its own waits for it with no limit
    /// and then frees everything, so the caller does not block and nothing
    /// is freed while the GPU may still use it. If the thread cannot start,
    /// the Vulkan objects are leaked (never freed under pending work); only
    /// the wgpu handles are dropped.
    fn defer(self) {
        // Every thread of the library is created by the conductor,
        // which counts and names it.
        let _ =
            iron_engine_runtime::conductor::spawn_dedicated("iron-video-graveyard", move || {
                #[cfg(test)]
                while hooks::HOLD_GRAVEYARD.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
                // SAFETY: the poll above returned, so every submission that
                // used these objects is done.
                unsafe { self.free() };
            });
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let waited = wait(&self.device, DROP_WAIT);
        let yard = Graveyard {
            device: self.device.clone(),
            raw: self.raw.clone(),
            render_pass: self.render_pass,
            vertex: self.vertex,
            fragment: self.fragment,
            passes: std::mem::take(&mut self.passes),
            output: self.output.take(),
            pending: std::mem::take(&mut self.pending),
        };
        if waited.is_ok() {
            // SAFETY: the wait above finished every submission; wgpu's own work
            // on these objects is done too, and the output image and memory go
            // with the wgpu texture.
            unsafe {
                let _ = self.raw.device_wait_idle();
                yard.free();
            }
        } else {
            yard.defer();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::hooks::{FAIL_IN, FORCE_BUSY, HOLD_GRAVEYARD};
    use crate::{Nv12, VideoError, VideoFrames};
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::{Mutex, MutexGuard};

    type Res<T> = Result<T, Box<dyn std::error::Error>>;

    /// The hooks are process-wide: the GPU tests of this module take turns.
    static TURN: Mutex<()> = Mutex::new(());

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
        _turn: MutexGuard<'static, ()>,
    }

    /// A Vulkan device opened with the sampler. No Vulkan is a failure unless
    /// `IRON_ALLOW_NO_VULKAN` is set (then the test is skipped, with a note).
    fn gpu() -> Res<Option<Gpu>> {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        FAIL_IN.store(-1, SeqCst);
        FORCE_BUSY.store(false, SeqCst);
        crate::set_enabled(true);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = match iron_engine_runtime::conductor::block_on(
            instance.request_adapter(&Default::default()),
        ) {
            Ok(adapter) => adapter,
            Err(e) => {
                if std::env::var_os("IRON_ALLOW_NO_VULKAN").is_some() {
                    eprintln!("SKIPPED (no Vulkan): no Vulkan adapter: {e}");
                    return Ok(None);
                }
                return Err(format!("no Vulkan adapter: {e}").into());
            }
        };
        let (device, queue) = iron_engine_runtime::conductor::block_on(crate::request_device(
            &adapter,
            &Default::default(),
        ))?;
        Ok(Some(Gpu {
            device,
            queue,
            _turn: turn,
        }))
    }

    /// Converts a `w × h` grey frame and submits it.
    fn frame(gpu: &Gpu, frames: &mut VideoFrames, w: u32, h: u32) -> Result<(), VideoError> {
        let y = vec![100u8; (w * h) as usize];
        let uv = vec![128u8; (w * h / 2) as usize];
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        frames.convert_nv12(&mut encoder, &Nv12::new(w, h, &y, &uv))?;
        gpu.queue.submit([encoder.finish()]);
        Ok(())
    }

    fn size(frames: &VideoFrames) -> Option<(u32, u32)> {
        frames.texture().map(|t| (t.width(), t.height()))
    }

    #[test]
    fn a_failed_conversion_keeps_the_previous_frame() -> Res<()> {
        let Some(gpu) = gpu()? else { return Ok(()) };
        let mut frames = VideoFrames::new(&gpu.device, &gpu.queue)?;
        frame(&gpu, &mut frames, 16, 8)?;
        assert_eq!(size(&frames), Some((16, 8)));
        // A frame of another size fails after its output was prepared.
        FAIL_IN.store(5, SeqCst); // the 5 steps of the new output pass, then the source image fails
        let err = frame(&gpu, &mut frames, 32, 16).err();
        FAIL_IN.store(-1, SeqCst);
        assert_eq!(err, Some(VideoError::Vulkan("nv12 image", -999)));
        assert_eq!(size(&frames), Some((16, 8)), "the old frame stays");
        // The next call converts normally.
        frame(&gpu, &mut frames, 32, 16)?;
        assert_eq!(size(&frames), Some((32, 16)));
        Ok(())
    }

    #[test]
    fn a_busy_gpu_gives_busy_and_the_next_call_tries_again() -> Res<()> {
        let Some(gpu) = gpu()? else { return Ok(()) };
        let mut frames = VideoFrames::new(&gpu.device, &gpu.queue)?;
        frame(&gpu, &mut frames, 16, 8)?;
        FORCE_BUSY.store(true, SeqCst);
        let resized = frame(&gpu, &mut frames, 32, 16).err();
        FORCE_BUSY.store(false, SeqCst);
        assert_eq!(resized, Some(VideoError::Busy));
        assert_eq!(
            size(&frames),
            Some((16, 8)),
            "a busy resize changes nothing"
        );
        frame(&gpu, &mut frames, 32, 16)?;
        assert_eq!(size(&frames), Some((32, 16)));
        Ok(())
    }

    fn live() -> isize {
        super::hooks::LIVE.load(SeqCst)
    }

    /// Lets wgpu release what the dropped frames held.
    fn settle(gpu: &Gpu) {
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }

    #[test]
    fn engine_creation_failing_at_any_step_leaves_nothing_alive() -> Res<()> {
        let Some(gpu) = gpu()? else { return Ok(()) };
        let base = live();
        let mut steps = None;
        for n in 0..100 {
            FAIL_IN.store(n, SeqCst);
            let made = VideoFrames::new(&gpu.device, &gpu.queue);
            FAIL_IN.store(-1, SeqCst);
            match made {
                Err(e) => {
                    assert!(matches!(e, VideoError::Vulkan(_, -999)), "{e:?}");
                    assert_eq!(live(), base, "an object leaked when step {n} failed");
                }
                Ok(frames) => {
                    drop(frames);
                    steps = Some(n);
                    break;
                }
            }
        }
        assert!(steps.is_some_and(|n| n >= 3), "steps seen: {steps:?}");
        assert_eq!(live(), base, "the engine did not free its objects");
        Ok(())
    }

    #[test]
    fn a_conversion_failing_at_any_step_leaves_nothing_alive() -> Res<()> {
        let Some(gpu) = gpu()? else { return Ok(()) };
        let base = live();
        // The first conversion makes the pass, the output and the frame's objects.
        let mut first_steps = None;
        for n in 0..200 {
            let mut frames = VideoFrames::new(&gpu.device, &gpu.queue)?;
            FAIL_IN.store(n, SeqCst);
            let result = frame(&gpu, &mut frames, 16, 8);
            FAIL_IN.store(-1, SeqCst);
            let failed = result.is_err();
            if failed {
                assert!(frames.texture().is_none(), "step {n}: no frame was made");
            }
            drop(frames);
            settle(&gpu);
            assert_eq!(live(), base, "an object leaked when step {n} failed");
            if !failed {
                first_steps = Some(n);
                break;
            }
        }
        assert!(
            first_steps.is_some_and(|n| n >= 15),
            "steps: {first_steps:?}"
        );
        // A resize: the old frame stays, and the new objects are freed.
        let mut resize_steps = None;
        for n in 0..200 {
            let mut frames = VideoFrames::new(&gpu.device, &gpu.queue)?;
            frame(&gpu, &mut frames, 16, 8)?;
            FAIL_IN.store(n, SeqCst);
            let result = frame(&gpu, &mut frames, 32, 16);
            FAIL_IN.store(-1, SeqCst);
            let failed = result.is_err();
            if failed {
                assert_eq!(
                    size(&frames),
                    Some((16, 8)),
                    "step {n}: the old frame stays"
                );
                frame(&gpu, &mut frames, 16, 8)?;
            }
            drop(frames);
            settle(&gpu);
            assert_eq!(live(), base, "an object leaked when step {n} failed");
            if !failed {
                resize_steps = Some(n);
                break;
            }
        }
        assert!(
            resize_steps.is_some_and(|n| n >= 10),
            "steps: {resize_steps:?}"
        );
        Ok(())
    }

    #[test]
    fn a_busy_gpu_at_drop_defers_the_free_instead_of_waiting() -> Res<()> {
        let Some(gpu) = gpu()? else { return Ok(()) };
        let base = live();
        let mut frames = VideoFrames::new(&gpu.device, &gpu.queue)?;
        frame(&gpu, &mut frames, 16, 8)?;
        HOLD_GRAVEYARD.store(true, SeqCst);
        FORCE_BUSY.store(true, SeqCst);
        let started = std::time::Instant::now();
        drop(frames);
        FORCE_BUSY.store(false, SeqCst);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(live() > base, "objects were freed while the GPU was busy");
        HOLD_GRAVEYARD.store(false, SeqCst);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while live() != base && std::time::Instant::now() < deadline {
            settle(&gpu);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(live(), base, "the graveyard did not free the objects");
        Ok(())
    }
}
