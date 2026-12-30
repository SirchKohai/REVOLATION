//! Rendu Vulkan demandé par certains moteurs (Xbox 360) : appareil partagé avec le moteur, puis copie de
//! chaque image vers la mémoire, où l'application la reprend comme celle d'un moteur logiciel.

use ash::vk::{self, Handle};
use std::ffi::{c_char, c_void};
use std::sync::{Condvar, Mutex};

pub const NEGOTIATION_VERSION: u32 = 2;

/// Contrat Libretro : appareil choisi par le moteur.
#[repr(C)]
struct Context {
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    queue: vk::Queue,
    queue_family_index: u32,
    presentation_queue: vk::Queue,
    presentation_queue_family_index: u32,
}

type Gipa = vk::PFN_vkGetInstanceProcAddr;
type InstanceWrapper = unsafe extern "C" fn(*mut c_void, *const vk::InstanceCreateInfo<'static>) -> vk::Instance;
type DeviceWrapper = unsafe extern "C" fn(vk::PhysicalDevice, *mut c_void, *const vk::DeviceCreateInfo<'static>) -> vk::Device;
type CreateDevice = unsafe extern "C" fn(
    *mut Context,
    vk::Instance,
    vk::PhysicalDevice,
    vk::SurfaceKHR,
    Gipa,
    *const *const c_char,
    u32,
    *const *const c_char,
    u32,
    *const vk::PhysicalDeviceFeatures,
) -> bool;
type CreateDevice2 =
    unsafe extern "C" fn(*mut Context, vk::Instance, vk::PhysicalDevice, vk::SurfaceKHR, Gipa, DeviceWrapper, *mut c_void) -> bool;

/// Fiche par laquelle le moteur participe à la création de l'appareil Vulkan.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Negotiation {
    interface_type: u32,
    version: u32,
    application_info: Option<unsafe extern "C" fn() -> *const vk::ApplicationInfo<'static>>,
    create_device: Option<CreateDevice>,
    destroy_device: Option<unsafe extern "C" fn()>,
    create_instance: Option<unsafe extern "C" fn(Gipa, *const vk::ApplicationInfo<'static>, InstanceWrapper, *mut c_void) -> vk::Instance>,
    create_device2: Option<CreateDevice2>,
}

impl Negotiation {
    /// Copie de la fiche du moteur ; les champs de la version 2 n'existent pas dans une fiche plus ancienne.
    pub unsafe fn read(p: *const c_void) -> Option<Self> {
        let head = p as *const u32;
        if p.is_null() || *head != 0 {
            return None;
        }
        let mut n = Negotiation {
            interface_type: 0,
            version: *head.add(1),
            application_info: None,
            create_device: None,
            destroy_device: None,
            create_instance: None,
            create_device2: None,
        };
        let size = if n.version >= 2 { size_of::<Self>() } else { std::mem::offset_of!(Self, create_instance) };
        std::ptr::copy_nonoverlapping(p as *const u8, &mut n as *mut Self as *mut u8, size);
        Some(n)
    }
}

#[repr(C)]
struct RetroImage {
    view: vk::ImageView,
    layout: vk::ImageLayout,
    create_info: vk::ImageViewCreateInfo<'static>,
}

#[repr(C)]
struct Interface {
    interface_type: u32,
    version: u32,
    handle: *mut c_void,
    instance: vk::Instance,
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    get_instance_proc_addr: Gipa,
    queue: vk::Queue,
    queue_index: u32,
    set_image: unsafe extern "C" fn(*mut c_void, *const RetroImage, u32, *const vk::Semaphore, u32),
    get_sync_index: unsafe extern "C" fn(*mut c_void) -> u32,
    get_sync_index_mask: unsafe extern "C" fn(*mut c_void) -> u32,
    set_command_buffers: unsafe extern "C" fn(*mut c_void, u32, *const vk::CommandBuffer),
    wait_sync_index: unsafe extern "C" fn(*mut c_void),
    lock_queue: unsafe extern "C" fn(*mut c_void),
    unlock_queue: unsafe extern "C" fn(*mut c_void),
    set_signal_semaphore: unsafe extern "C" fn(*mut c_void, vk::Semaphore),
}

/// Ce que le moteur a confié pour l'image en cours.
#[derive(Default)]
struct Pending {
    image: Option<Source>,
    waits: Vec<vk::Semaphore>,
    commands: Vec<vk::CommandBuffer>,
    signal: vk::Semaphore,
    sync: u32,
}

#[derive(Clone, Copy)]
struct Source {
    image: vk::Image,
    format: vk::Format,
    layout: vk::ImageLayout,
    level: u32,
    layer: u32,
    family: u32,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static QUEUE_BUSY: Mutex<bool> = Mutex::new(false);
static QUEUE_FREE: Condvar = Condvar::new();
const SYNC_COUNT: u32 = 3;

fn with_pending<R>(f: impl FnOnce(&mut Pending) -> R) -> R {
    let mut g = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Pending::default))
}

unsafe extern "C" fn set_image(_: *mut c_void, image: *const RetroImage, n: u32, semaphores: *const vk::Semaphore, family: u32) {
    let Some(img) = image.as_ref() else { return };
    let range = img.create_info.subresource_range;
    let waits = if n == 0 || semaphores.is_null() { Vec::new() } else { std::slice::from_raw_parts(semaphores, n as usize).to_vec() };
    with_pending(|p| {
        p.image = Some(Source {
            image: img.create_info.image,
            format: img.create_info.format,
            layout: img.layout,
            level: range.base_mip_level,
            layer: range.base_array_layer,
            family,
        });
        p.waits = waits;
    });
}

unsafe extern "C" fn get_sync_index(_: *mut c_void) -> u32 {
    with_pending(|p| p.sync)
}

unsafe extern "C" fn get_sync_index_mask(_: *mut c_void) -> u32 {
    (1 << SYNC_COUNT) - 1
}

unsafe extern "C" fn set_command_buffers(_: *mut c_void, n: u32, cmds: *const vk::CommandBuffer) {
    let list = if n == 0 || cmds.is_null() { Vec::new() } else { std::slice::from_raw_parts(cmds, n as usize).to_vec() };
    with_pending(|p| p.commands = list);
}

// `present` attend la fin de sa copie avant de rendre la main : rien ne reste en vol.
unsafe extern "C" fn wait_sync_index(_: *mut c_void) {}

unsafe extern "C" fn lock_queue(_: *mut c_void) {
    let mut busy = QUEUE_BUSY.lock().unwrap_or_else(|e| e.into_inner());
    while *busy {
        busy = QUEUE_FREE.wait(busy).unwrap_or_else(|e| e.into_inner());
    }
    *busy = true;
}

unsafe extern "C" fn unlock_queue(_: *mut c_void) {
    *QUEUE_BUSY.lock().unwrap_or_else(|e| e.into_inner()) = false;
    QUEUE_FREE.notify_one();
}

unsafe extern "C" fn set_signal_semaphore(_: *mut c_void, s: vk::Semaphore) {
    with_pending(|p| p.signal = s);
}

unsafe extern "C" fn instance_wrapper(opaque: *mut c_void, info: *const vk::InstanceCreateInfo<'static>) -> vk::Instance {
    let entry = &*(opaque as *const ash::Entry);
    entry.create_instance(&*info, None).map_or(vk::Instance::null(), |i| i.handle())
}

unsafe extern "C" fn device_wrapper(gpu: vk::PhysicalDevice, opaque: *mut c_void, info: *const vk::DeviceCreateInfo<'static>) -> vk::Device {
    let instance = &*(opaque as *const ash::Instance);
    instance.create_device(gpu, &*info, None).map_or(vk::Device::null(), |d| d.handle())
}

/// Vulkan est-il installé sur cet ordinateur ?
pub fn supported() -> bool {
    unsafe { ash::Entry::load() }.is_ok()
}

/// Image et mémoire de lecture, refaites quand la taille du jeu change.
struct Target {
    size: (u32, u32),
    format: vk::Format,
    image: vk::Image,
    image_memory: vk::DeviceMemory,
    buffer: vk::Buffer,
    buffer_memory: vk::DeviceMemory,
    mapped: *mut u8,
}

pub struct HwVk {
    _entry: ash::Entry,
    instance: ash::Instance,
    gpu: vk::PhysicalDevice,
    device: ash::Device,
    queue: vk::Queue,
    family: u32,
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    target: Option<Target>,
    negotiation: Option<Negotiation>,
    interface: Box<Interface>,
}

fn err(what: &str, e: vk::Result) -> String {
    format!("Vulkan : {what} ({e:?})")
}

impl HwVk {
    pub fn new(negotiation: Option<Negotiation>, version: (u32, u32)) -> Result<Self, String> {
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *QUEUE_BUSY.lock().unwrap_or_else(|e| e.into_inner()) = false;
        unsafe {
            let entry = ash::Entry::load().map_err(|_| "Vulkan est absent : mets à jour le pilote de ta carte graphique.".to_string())?;
            let gipa = entry.static_fn().get_instance_proc_addr;
            let n = negotiation;

            let fallback = vk::ApplicationInfo::default().api_version(vk::make_api_version(0, version.0.max(1), version.1, 0));
            let app = n.and_then(|n| n.application_info).map(|f| f()).filter(|p| !p.is_null()).unwrap_or(&fallback);
            let mut handle = vk::Instance::null();
            if let Some(create) = n.filter(|n| n.version >= 2).and_then(|n| n.create_instance) {
                handle = create(gipa, app, instance_wrapper, &entry as *const _ as *mut c_void);
            }
            let instance = if handle.is_null() {
                let info = vk::InstanceCreateInfo::default().application_info(&*app);
                entry.create_instance(&info, None).map_err(|e| err("démarrage impossible", e))?
            } else {
                ash::Instance::load(entry.static_fn(), handle)
            };

            // La carte dédiée d'abord, puis le choix du moteur.
            let gpus = instance.enumerate_physical_devices().unwrap_or_default();
            let best = gpus.iter().copied().max_by_key(|&g| match instance.get_physical_device_properties(g).device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 2,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
                _ => 0,
            });
            let Some(best) = best else {
                instance.destroy_instance(None);
                return Err("Aucune carte graphique compatible Vulkan.".into());
            };
            let mut ctx: Context = std::mem::zeroed();
            let mut ready = false;
            if let Some(n) = n.filter(|n| n.create_device.is_some() || (n.version >= 2 && n.create_device2.is_some())) {
                for gpu in [best, vk::PhysicalDevice::null()] {
                    let (inst, surface) = (instance.handle(), vk::SurfaceKHR::null());
                    let ok = match (n.create_device2.filter(|_| n.version >= 2), n.create_device) {
                        (Some(f), _) => f(&mut ctx, inst, gpu, surface, gipa, device_wrapper, &instance as *const _ as *mut c_void),
                        (None, Some(f)) => {
                            let none = std::ptr::null();
                            f(&mut ctx, inst, gpu, surface, gipa, none, 0, none, 0, &vk::PhysicalDeviceFeatures::default())
                        }
                        _ => false,
                    };
                    ready = ok && !ctx.device.is_null();
                    if ready {
                        break;
                    }
                }
                if !ready {
                    instance.destroy_instance(None);
                    return Err("Ta carte graphique n'a pas les fonctions Vulkan demandées par ce moteur.".into());
                }
            }
            if !ready {
                ctx = Self::default_device(&instance, best)?;
            }

            let device = ash::Device::load(instance.fp_v1_0(), ctx.device);
            let family = ctx.queue_family_index;
            let pool_info = vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
            let pool = device.create_command_pool(&pool_info, None).map_err(|e| err("file de commandes", e))?;
            let cmd = device
                .allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1))
                .map_err(|e| err("file de commandes", e))?[0];
            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).map_err(|e| err("synchronisation", e))?;
            let interface = Box::new(Interface {
                interface_type: 0,
                version: 5,
                handle: std::ptr::null_mut(),
                instance: instance.handle(),
                gpu: ctx.gpu,
                device: ctx.device,
                get_device_proc_addr: instance.fp_v1_0().get_device_proc_addr,
                get_instance_proc_addr: gipa,
                queue: ctx.queue,
                queue_index: family,
                set_image,
                get_sync_index,
                get_sync_index_mask,
                set_command_buffers,
                wait_sync_index,
                lock_queue,
                unlock_queue,
                set_signal_semaphore,
            });
            Ok(Self { _entry: entry, instance, gpu: ctx.gpu, device, queue: ctx.queue, family, pool, cmd, fence, target: None, negotiation, interface })
        }
    }

    unsafe fn default_device(instance: &ash::Instance, gpu: vk::PhysicalDevice) -> Result<Context, String> {
        let need = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
        let family = instance
            .get_physical_device_queue_family_properties(gpu)
            .iter()
            .position(|q| q.queue_flags.contains(need))
            .ok_or("Carte graphique sans file de dessin Vulkan.")? as u32;
        let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&[1.0])];
        let features = instance.get_physical_device_features(gpu);
        let info = vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&features);
        let device = instance.create_device(gpu, &info, None).map_err(|e| err("appareil refusé", e))?;
        let queue = device.get_device_queue(family, 0);
        Ok(Context { gpu, device: device.handle(), queue, queue_family_index: family, presentation_queue: queue, presentation_queue_family_index: family })
    }

    /// Fiche remise au moteur (`GET_HW_RENDER_INTERFACE`) ; valable tant que `self` existe.
    pub fn interface(&self) -> *const c_void {
        &*self.interface as *const Interface as *const c_void
    }

    unsafe fn allocate(&self, req: vk::MemoryRequirements, wanted: &[vk::MemoryPropertyFlags]) -> Result<vk::DeviceMemory, String> {
        let props = self.instance.get_physical_device_memory_properties(self.gpu);
        let fits = |i: u32, w| req.memory_type_bits >> i & 1 != 0 && props.memory_types[i as usize].property_flags.contains(w);
        let index = wanted.iter().find_map(|&w| (0..props.memory_type_count).find(|&i| fits(i, w))).ok_or("Vulkan : mémoire introuvable")?;
        let info = vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(index);
        self.device.allocate_memory(&info, None).map_err(|e| err("mémoire", e))
    }

    unsafe fn free_target(&mut self) {
        if let Some(t) = self.target.take() {
            self.device.destroy_image(t.image, None);
            self.device.free_memory(t.image_memory, None);
            self.device.destroy_buffer(t.buffer, None);
            self.device.free_memory(t.buffer_memory, None);
        }
    }

    unsafe fn prepare(&mut self, size: (u32, u32), format: vk::Format) -> Result<(), String> {
        if self.target.as_ref().is_some_and(|t| t.size == size && t.format == format) {
            return Ok(());
        }
        self.free_target();
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: size.0, height: size.1, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST);
        let image = self.device.create_image(&info, None).map_err(|e| err("image", e))?;
        let image_memory = self.allocate(self.device.get_image_memory_requirements(image), &[vk::MemoryPropertyFlags::DEVICE_LOCAL])?;
        let bytes = size.0 as u64 * size.1 as u64 * 4;
        let info = vk::BufferCreateInfo::default().size(bytes).usage(vk::BufferUsageFlags::TRANSFER_DST);
        let buffer = self.device.create_buffer(&info, None).map_err(|e| err("tampon", e))?;
        let visible = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let wanted = [visible | vk::MemoryPropertyFlags::HOST_CACHED, visible];
        let buffer_memory = self.allocate(self.device.get_buffer_memory_requirements(buffer), &wanted)?;
        self.device.bind_image_memory(image, image_memory, 0).map_err(|e| err("image", e))?;
        self.device.bind_buffer_memory(buffer, buffer_memory, 0).map_err(|e| err("tampon", e))?;
        let mapped = self.device.map_memory(buffer_memory, 0, bytes, vk::MemoryMapFlags::empty()).map_err(|e| err("tampon", e))? as *mut u8;
        self.target = Some(Target { size, format, image, image_memory, buffer, buffer_memory, mapped });
        Ok(())
    }

    /// Copie l'image du moteur dans `out` (RVBA). Sans image prête, seules ses commandes sont exécutées.
    pub fn present(&mut self, frame: Option<(usize, usize)>, out: &mut Vec<u8>) -> Result<bool, String> {
        let (source, waits, commands, signal) = with_pending(|p| {
            p.sync = (p.sync + 1) % SYNC_COUNT;
            (p.image, std::mem::take(&mut p.waits), std::mem::take(&mut p.commands), std::mem::take(&mut p.signal))
        });
        let picture = source.zip(frame).filter(|(_, (w, h))| *w > 0 && *h > 0);
        if picture.is_none() && commands.is_empty() && signal.is_null() && waits.is_empty() {
            return Ok(false);
        }
        unsafe {
            if let Some((src, (w, h))) = picture {
                // Même famille de couleurs que la source : la copie ne doit pas changer la luminosité.
                let srgb = matches!(src.format, vk::Format::R8G8B8A8_SRGB | vk::Format::B8G8R8A8_SRGB | vk::Format::A8B8G8R8_SRGB_PACK32);
                self.prepare((w as u32, h as u32), if srgb { vk::Format::R8G8B8A8_SRGB } else { vk::Format::R8G8B8A8_UNORM })?;
            }
            let d = &self.device;
            let begin = vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            d.begin_command_buffer(self.cmd, &begin).map_err(|e| err("commandes", e))?;
            if let (Some((src, (w, h))), Some(t)) = (picture, &self.target) {
                self.record_copy(src, t, w as i32, h as i32);
            }
            d.end_command_buffer(self.cmd).map_err(|e| err("commandes", e))?;

            let mut all = commands;
            all.push(self.cmd);
            let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; waits.len()];
            let signals = [signal];
            let mut submit = vk::SubmitInfo::default().command_buffers(&all).wait_semaphores(&waits).wait_dst_stage_mask(&stages);
            if !signal.is_null() {
                submit = submit.signal_semaphores(&signals);
            }
            lock_queue(std::ptr::null_mut());
            let sent = d.queue_submit(self.queue, &[submit], self.fence);
            unlock_queue(std::ptr::null_mut());
            sent.map_err(|e| err("envoi", e))?;
            d.wait_for_fences(&[self.fence], true, 5_000_000_000).map_err(|e| err("carte graphique bloquée", e))?;
            let _ = d.reset_fences(&[self.fence]);
            if let (Some(_), Some(t)) = (picture, &self.target) {
                let bytes = std::slice::from_raw_parts(t.mapped, t.size.0 as usize * t.size.1 as usize * 4);
                out.clear();
                out.extend_from_slice(bytes);
                for px in out.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    unsafe fn record_copy(&self, src: Source, t: &Target, w: i32, h: i32) {
        let d = &self.device;
        let (all, transfer) = (vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::TRANSFER);
        let color = vk::ImageAspectFlags::COLOR;
        let barrier = |image, level, layer, from, to, access: (vk::AccessFlags, vk::AccessFlags)| {
            vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(access.0)
                .dst_access_mask(access.1)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(vk::ImageSubresourceRange { aspect_mask: color, base_mip_level: level, level_count: 1, base_array_layer: layer, layer_count: 1 })
        };
        let own = src.family != vk::QUEUE_FAMILY_IGNORED && src.family != self.family;
        // Une image en disposition générale ne doit pas en changer : le moteur peut la relire en même temps.
        let read = if src.layout == vk::ImageLayout::GENERAL { src.layout } else { vk::ImageLayout::TRANSFER_SRC_OPTIMAL };
        let write = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        let (mem_r, mem_w) = (vk::AccessFlags::TRANSFER_READ, vk::AccessFlags::TRANSFER_WRITE);
        let mut take = barrier(src.image, src.level, src.layer, src.layout, read, (vk::AccessFlags::MEMORY_WRITE, mem_r));
        let mut give = barrier(src.image, src.level, src.layer, read, src.layout, (mem_r, vk::AccessFlags::MEMORY_READ));
        if own {
            take = take.src_queue_family_index(src.family).dst_queue_family_index(self.family);
            give = give.src_queue_family_index(self.family).dst_queue_family_index(src.family);
        }
        let first = [take, barrier(t.image, 0, 0, vk::ImageLayout::UNDEFINED, write, (vk::AccessFlags::empty(), mem_w))];
        d.cmd_pipeline_barrier(self.cmd, all, transfer, vk::DependencyFlags::empty(), &[], &[], &first);
        let layers = |level, layer| vk::ImageSubresourceLayers { aspect_mask: color, mip_level: level, base_array_layer: layer, layer_count: 1 };
        let area = [vk::Offset3D::default(), vk::Offset3D { x: w, y: h, z: 1 }];
        let blit = vk::ImageBlit { src_subresource: layers(src.level, src.layer), src_offsets: area, dst_subresource: layers(0, 0), dst_offsets: area };
        d.cmd_blit_image(self.cmd, src.image, read, t.image, write, &[blit], vk::Filter::NEAREST);
        let next = [give, barrier(t.image, 0, 0, write, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, (mem_w, mem_r))];
        d.cmd_pipeline_barrier(self.cmd, transfer, all, vk::DependencyFlags::empty(), &[], &[], &next);
        let copy = vk::BufferImageCopy::default()
            .image_subresource(layers(0, 0))
            .image_extent(vk::Extent3D { width: t.size.0, height: t.size.1, depth: 1 });
        d.cmd_copy_image_to_buffer(self.cmd, t.image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, t.buffer, &[copy]);
        let host = vk::BufferMemoryBarrier::default()
            .buffer(t.buffer)
            .size(vk::WHOLE_SIZE)
            .src_access_mask(mem_w)
            .dst_access_mask(vk::AccessFlags::HOST_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        d.cmd_pipeline_barrier(self.cmd, transfer, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &[host], &[]);
    }
}

impl Drop for HwVk {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            self.free_target();
            self.device.destroy_fence(self.fence, None);
            self.device.destroy_command_pool(self.pool, None);
            if let Some(f) = self.negotiation.and_then(|n| n.destroy_device) {
                f();
            }
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
