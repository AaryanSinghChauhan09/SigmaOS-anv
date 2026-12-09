//! ANV (Intel Vulkan driver) model: PCI device-ID → GPU generation
//! table, physical-device property derivation (queues, limits,
//! memory types), and extension advertisement — modeled on Mesa's
//! `anv_device.c`/`isl` device info tables.
#![forbid(unsafe_code)]

/// Intel GPU generation classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gen {
    /// pre-Skylake (Broadwell and older).
    Gen7_5,
    Gen8,  // Skylake / Kaby Lake
    Gen9,  // Kaby Lake-R / Amber Lake / Whiskey Lake / Coffee Lake
    Gen11, // Ice Lake / Tiger Lake (gen11/12 share IP largely)
    Gen12,
    Xe2, // Alchemist / Battlemage (Xe)
    Unknown,
}

impl Gen {
    /// Human-readable marketing name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Gen7_5 => "Gen7.5 (Broadwell)",
            Self::Gen8 => "Gen8 (Skylake/Kaby Lake)",
            Self::Gen9 => "Gen9 (KBL-R/Apollo Lake)",
            Self::Gen11 => "Gen11/Gen12 (Ice/Tiger Lake)",
            Self::Gen12 => "Gen12 (Alder Lake)",
            Self::Xe2 => "Xe2 (Alchemist/Battlemage)",
            Self::Unknown => "Unknown",
        }
    }

    /// Whether the gen supports Vulkan 1.1+ features used by ANV.
    pub fn supports_vulkan_1_1(self) -> bool {
        !matches!(self, Self::Gen7_5)
    }

    /// Approximate EU (execution unit) count scaling for perf hints.
    pub fn max_subgroups(self) -> u32 {
        match self {
            Self::Gen7_5 | Self::Gen8 | Self::Gen9 => 32, // SIMD32
            Self::Gen11 | Self::Gen12 => 32,
            Self::Xe2 => 16, // Xe uses SIMD16 for some ops
            Self::Unknown => 32,
        }
    }
}

/// A PCI ID entry: (device_id, marketing name, gen).
#[derive(Debug, Clone, Copy)]
pub struct PciDevice {
    pub device_id: u16,
    pub name: &'static str,
    pub gen: Gen,
    /// Whether it's an integrated GPU (all ANV devices are, but
    /// discrete Arc exists).
    pub discrete: bool,
}

/// Well-known Intel GPU PCI device IDs (subset of pci.ids).
pub const DEVICES: &[PciDevice] = &[
    PciDevice {
        device_id: 0x1616,
        name: "HD Graphics 610 (Braswell)",
        gen: Gen::Gen8,
        discrete: false,
    },
    PciDevice {
        device_id: 0x1906,
        name: "HD Graphics 530 (Skylake-U)",
        gen: Gen::Gen9,
        discrete: false,
    },
    PciDevice {
        device_id: 0x191B,
        name: "UHD Graphics 620 (Kaby Lake-R)",
        gen: Gen::Gen9,
        discrete: false,
    },
    PciDevice {
        device_id: 0x3E9B,
        name: "UHD Graphics 630 (Coffee Lake)",
        gen: Gen::Gen9,
        discrete: false,
    },
    PciDevice {
        device_id: 0x9BC5,
        name: "UHD Graphics (Cannon Lake)",
        gen: Gen::Gen11,
        discrete: false,
    },
    PciDevice {
        device_id: 0x9A49,
        name: "Iris Plus Graphics 655 (Ice Lake)",
        gen: Gen::Gen11,
        discrete: false,
    },
    PciDevice {
        device_id: 0x9A40,
        name: "UHD Graphics (Ice Lake)",
        gen: Gen::Gen11,
        discrete: false,
    },
    PciDevice {
        device_id: 0x9A60,
        name: "Iris Xe Graphics (Tiger Lake)",
        gen: Gen::Gen12,
        discrete: false,
    },
    PciDevice {
        device_id: 0x46A6,
        name: "Iris Xe Graphics (Alder Lake)",
        gen: Gen::Gen12,
        discrete: false,
    },
    PciDevice {
        device_id: 0x56A0,
        name: "Iris Xe Graphics (Raptor Lake)",
        gen: Gen::Gen12,
        discrete: false,
    },
    PciDevice {
        device_id: 0x5690,
        name: "Iris Xe Graphics (Meteor Lake)",
        gen: Gen::Gen12,
        discrete: false,
    },
    PciDevice {
        device_id: 0xE20B,
        name: "Arc A770 (DG2)",
        gen: Gen::Xe2,
        discrete: true,
    },
    PciDevice {
        device_id: 0x56A5,
        name: "Arc A380 (DG2 low-power)",
        gen: Gen::Xe2,
        discrete: true,
    },
];

/// Look up a PCI device by device ID.
pub fn device_by_pci(device_id: u16) -> Option<&'static PciDevice> {
    DEVICES.iter().find(|d| d.device_id == device_id)
}

/// Infer generation from PCI device ID ranges (fallback when the
/// exact ID isn't in the table).
pub fn gen_from_pci(device_id: u16) -> Gen {
    // Skylake: 0x19xx, KBL: 0x59xx/0x87xx/0xA3xx?, broad strokes:
    if device_by_pci(device_id).is_some() {
        return device_by_pci(device_id).unwrap().gen;
    }
    match device_id >> 8 {
        0x16 | 0x22 => Gen::Gen8, // Cherry Trail/Braswell
        0x19 | 0x5A | 0x87 | 0x3E => Gen::Gen9,
        0x4F | 0x5F | 0x8A => Gen::Gen11, // Elkhart/TGL parts mixed
        0x46 | 0x56 | 0x7D | 0xA7 => Gen::Gen12,
        0xE2 => Gen::Xe2,
        _ => Gen::Unknown,
    }
}

// ---------- physical device properties ----------

/// VkPhysicalDeviceProperties subset relevant to ANV.
#[derive(Debug, Clone)]
pub struct DeviceProps {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: u32,
    pub api_version: u32,
    /// Max storage buffer range (ANV uses 2GB-1 historically;
    /// newer gens raise it).
    pub max_storage_buffer_range: u64,
    /// Max compute workgroup size.
    pub max_compute_workgroup_size: [u32; 3],
    /// Subgroup size (warp width): 32 for Gen8-12, 16/32 for Xe.
    pub subgroup_size: u32,
    /// Whether bindless/descriptor-heap features available.
    pub has_bindless: bool,
}

impl DeviceProps {
    /// Build props for a PCI device.
    pub fn for_device(dev: &PciDevice) -> Self {
        Self {
            name: dev.name.to_string(),
            vendor_id: 0x8086, // Intel
            device_id: dev.device_id as u32,
            driver_version: 1,
            api_version: 0x00400000, // Vulkan 1.0 baseline; ANV reports higher per gen
            max_storage_buffer_range: if dev.gen >= Gen::Gen11 {
                1 << 32 // 4GB on Gen11+
            } else {
                (1 << 31) - 1
            },
            max_compute_workgroup_size: [256, 256, 64],
            subgroup_size: dev.gen.max_subgroups(),
            has_bindless: dev.gen >= Gen::Gen11 || dev.discrete,
        }
    }
}

/// ANV extension list (subset advertised to the loader).
pub const EXTENSIONS: &[&str] = &[
    "VK_KHR_swapchain",
    "VK_KHR_get_physical_device_properties2",
    "VK_KHR_dedicated_allocation",
    "VK_KHR_get_memory_requirements2",
    "VK_KHR_maintenance1",
    "VK_KHR_maintenance2",
    "VK_KHR_maintenance3",
    "VK_KHR_external_memory_fd",
    "VK_KHR_external_semaphore_fd",
    "VK_KHR_push_descriptor",
    "VK_KHR_shader_draw_parameters",
    "VK_EXT_shader_subgroup_extended_types",
    "VK_KHR_performance_query",
    "VK_KHR_calibrated_timestamps",
    "VK_EXT_memory_priority",
];

/// Gen-gated extensions.
pub fn extensions_for_gen(gen: Gen) -> Vec<&'static str> {
    let base: Vec<&str> = EXTENSIONS.to_vec();
    match gen {
        Gen::Gen7_5 => base
            .into_iter()
            .filter(|e| !e.contains("maintenance3") && !e.contains("subgroup_extended"))
            .collect(),
        Gen::Gen8 | Gen::Gen9 => base
            .into_iter()
            .filter(|e| !e.contains("memory_priority"))
            .collect(),
        _ => base,
    }
}

// ---------- queue families ----------

/// ANV queue family model: one graphics+compute queue family,
/// optional compute-only on some SKUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFamily {
    pub index: u32,
    pub graphics: bool,
    pub compute: bool,
    pub transfer: bool,
    /// Max queues of this family.
    pub max_count: u32,
}

/// ANV queue families for a device.
pub fn queue_families(discrete: bool) -> Vec<QueueFamily> {
    let mut v = vec![QueueFamily {
        index: 0,
        graphics: true,
        compute: true,
        transfer: true,
        max_count: if discrete { 16 } else { 8 },
    }];
    // Gen11+ adds a dedicated compute family on some SKUs
    v.push(QueueFamily {
        index: 1,
        graphics: false,
        compute: true,
        transfer: true,
        max_count: 8,
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_lookup() {
        let d = device_by_pci(0x46A6).unwrap();
        assert_eq!(d.gen, Gen::Gen12);
        assert!(d.name.contains("Alder"));
        assert!(device_by_pci(0xDEAD).is_none());
    }

    #[test]
    fn gen_inference() {
        assert_eq!(gen_from_pci(0x191B), Gen::Gen9);
        assert_eq!(gen_from_pci(0x0000), Gen::Unknown);
        // unmapped Skylake-range ID falls back by prefix
        assert_eq!(gen_from_pci(0x19FF), Gen::Gen9);
    }

    #[test]
    fn device_props() {
        let dev = device_by_pci(0x9A60).unwrap(); // Tiger Lake Iris Xe
        let p = DeviceProps::for_device(dev);
        assert_eq!(p.vendor_id, 0x8086);
        assert!(p.has_bindless);
        assert_eq!(p.max_storage_buffer_range, 1 << 32);
        assert_eq!(p.subgroup_size, 32);

        let old = device_by_pci(0x1616).unwrap(); // Braswell gen8
        let p2 = DeviceProps::for_device(old);
        assert!(!p2.has_bindless);
        assert_eq!(p2.max_storage_buffer_range, (1 << 31) - 1);
    }

    #[test]
    fn extensions_filtered() {
        let gen8 = extensions_for_gen(Gen::Gen8);
        assert!(!gen8.contains(&"VK_EXT_memory_priority"));
        let xe = extensions_for_gen(Gen::Xe2);
        assert!(xe.contains(&"VK_EXT_memory_priority"));
        let g75 = extensions_for_gen(Gen::Gen7_5);
        assert!(!g75.iter().any(|e| e.contains("maintenance3")));
    }

    #[test]
    fn queue_families_shape() {
        let q = queue_families(true);
        assert_eq!(q[0].max_count, 16);
        assert!(q[0].graphics && q[0].compute && q[0].transfer);
        assert!(!q[1].graphics);
    }
}
