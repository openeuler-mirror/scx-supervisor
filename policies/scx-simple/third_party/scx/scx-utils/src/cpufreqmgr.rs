// SPDX-License-Identifier: GPL-2.0-only
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use anyhow::{anyhow, Context, Result};

use crate::Cpumask;

static MAX_CPU_NR: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static CPU_FREQ_CACHE: RefCell<CpuFreqCacheManager> = RefCell::new(CpuFreqCacheManager::new());
}
/// Manager for CPU frequency cache
#[derive(Debug)]
struct CpuFreqCacheManager {
    /// Map from CPU ID to cache entry
    cpu_to_cache: HashMap<usize, CpuFreqCache>,
    /// Map from policy ID to list of CPU IDs
    policy_to_cpus: HashMap<usize, Vec<usize>>,
    /// Whether the cache has been initialized
    initialized: bool,
}

impl CpuFreqCacheManager {
    fn new() -> Self {
        Self {
            cpu_to_cache: HashMap::new(),
            policy_to_cpus: HashMap::new(),
            initialized: false,
        }
    }

    fn get_cache(&self, cpu_id: usize) -> Option<&CpuFreqCache> {
        self.cpu_to_cache.get(&cpu_id)
    }

    fn get_cache_mut(&mut self, cpu_id: usize) -> Option<&mut CpuFreqCache> {
        self.cpu_to_cache.get_mut(&cpu_id)
    }

    fn get_cpus_for_policy(&self, policy_id: usize) -> Option<&Vec<usize>> {
        self.policy_to_cpus.get(&policy_id)
    }

    fn insert_cache(&mut self, cpu_id: usize, cache: CpuFreqCache) {
        let policy_id = cache.policy_id;
        self.cpu_to_cache.insert(cpu_id, cache);
        self.policy_to_cpus
            .entry(policy_id)
            .or_insert_with(Vec::new)
            .push(cpu_id);
    }

    fn clear(&mut self) {
        self.cpu_to_cache.clear();
        self.policy_to_cpus.clear();
        self.initialized = false;
    }

    fn is_initialized(&self) -> bool {
        self.initialized
    }

    fn set_initialized(&mut self, value: bool) {
        self.initialized = value;
    }

    fn len(&self) -> usize {
        self.cpu_to_cache.len()
    }
}

#[cfg(test)]
mod extended_tests {
    use super::*;
    use std::collections::HashMap;

    /// Test comprehensive CPU frequency manager initialization
    #[test]
    fn test_cpufreq_init_comprehensive() {
        // Test initialization without force
        match cpufreq_init(false) {
            Ok(cpu_count) => {
                println!("CPU frequency manager initialized with {} CPUs", cpu_count);
                assert!(cpu_count > 0, "Should find at least one CPU with frequency scaling");

                // Verify cache is now initialized
                assert!(is_cache_initialized(), "Cache should be initialized after successful init");

                // Test initialization with force (should reinitialize)
                match cpufreq_init(true) {
                    Ok(cpu_count_force) => {
                        println!("CPU frequency manager reinitialized with {} CPUs", cpu_count_force);
                        assert!(cpu_count_force > 0);
                        assert_eq!(cpu_count, cpu_count_force, "CPU count should be consistent");
                    }
                    Err(e) => {
                        println!("Failed to reinitialize CPU frequency manager: {}", e);
                        panic!("Reinitialization should succeed if initial initialization succeeded");
                    }
                }
            }
            Err(e) => {
                println!("CPU frequency manager initialization failed: {}", e);
                // This might be expected if the system doesn't support frequency scaling
                if e.to_string().contains("not supported") {
                    println!("System does not support CPU frequency scaling, skipping comprehensive test");
                    return;
                }
                panic!("Initialization failed unexpectedly: {}", e);
            }
        }
    }

    /// Test policy ID retrieval for multiple CPUs
    #[test]
    fn test_get_policy_id_multiple_cpus() {
        if !is_cpufreq_supported() {
            println!("CPU frequency scaling not supported, skipping policy ID test");
            return;
        }

        // Initialize cache first
        if let Err(e) = cpufreq_init(false) {
            println!("Failed to initialize cache: {}", e);
            return;
        }

        // Test policy ID retrieval for first few CPUs
        let mut policy_map: HashMap<usize, Vec<usize>> = HashMap::new();
        let max_test_cpus = 8; // Test first 8 CPUs

        for cpu_id in 0..max_test_cpus {
            match get_policy_id(cpu_id) {
                Ok(policy_id) => {
                    println!("CPU {} -> Policy {}", cpu_id, policy_id);
                    policy_map.entry(policy_id).or_insert_with(Vec::new).push(cpu_id);
                }
                Err(e) => {
                    println!("Could not get policy ID for CPU {}: {}", cpu_id, e);
                    // This might be expected if the CPU doesn't exist or support frequency scaling
                }
            }
        }

        // Validate policy mapping
        assert!(!policy_map.is_empty(), "Should find at least one policy");

        let total_cpus_mapped: usize = policy_map.values().map(|cpus| cpus.len()).sum();
        println!("Total CPUs with policy mapping: {}", total_cpus_mapped);

        if total_cpus_mapped > 0 {
            // Test that CPUs in the same policy have consistent data
            for (policy_id, cpus) in &policy_map {
                if cpus.len() > 1 {
                    println!("Policy {} contains CPUs: {:?}", policy_id, cpus);

                    // All CPUs in the same policy should have the same governor
                    let first_cpu_governor = get_current_governor(*policy_id);
                    if let Ok(governor) = first_cpu_governor {
                        for &cpu_id in cpus {
                            match get_cpu_freq_info(cpu_id) {
                                Ok(info) => {
                                    assert_eq!(info.policy_id, *policy_id);
                                    assert_eq!(info.governor, governor);
                                }
                                Err(e) => println!("Could not get freq info for CPU {}: {}", cpu_id, e),
                            }
                        }
                    }
                }
            }
        }
    }

    /// Test governor availability and setting
    #[test]
    fn test_governor_availability_and_setting() {
        if !is_cpufreq_supported() {
            println!("CPU frequency scaling not supported, skipping governor test");
            return;
        }

        // Initialize cache first
        if let Err(e) = cpufreq_init(false) {
            println!("Failed to initialize cache: {}", e);
            return;
        }

        // Get policy ID for CPU 0
        let policy_id = match get_policy_id(0) {
            Ok(id) => id,
            Err(e) => {
                println!("Could not get policy ID for CPU 0: {}", e);
                return;
            }
        };

        // Test available governors
        match get_available_governors(policy_id) {
            Ok(available_governors) => {
                println!("Available governors for policy {}: {:?}", policy_id, available_governors);
                assert!(!available_governors.is_empty(), "Should have at least one governor");

                // Test current governor
                match get_current_governor(policy_id) {
                    Ok(current_governor) => {
                        println!("Current governor for policy {}: {}", policy_id, current_governor);
                        assert!(available_governors.contains(&current_governor),
                            "Current governor should be in available governors list");

                        // Test frequency information consistency
                        match get_cpu_freq_info(0) {
                            Ok(info) => {
                                assert_eq!(info.policy_id, policy_id);
                                assert_eq!(info.governor, current_governor);
                                assert!(info.available_governors.contains(&current_governor));

                                // Validate frequency ranges
                                assert!(info.current_freq >= info.min_freq);
                                assert!(info.current_freq <= info.max_freq);
                                assert!(info.min_freq < info.max_freq);

                                println!("Frequency info validation passed for CPU 0");
                                println!("  Current: {} kHz, Min: {} kHz, Max: {} kHz",
                                    info.current_freq, info.min_freq, info.max_freq);
                            }
                            Err(e) => println!("Could not get comprehensive freq info: {}", e),
                        }
                    }
                    Err(e) => println!("Could not get current governor: {}", e),
                }
            }
            Err(e) => println!("Could not get available governors: {}", e),
        }
    }

    /// Test comprehensive cache operations
    #[test]
    fn test_cache_operations_comprehensive() {
        if !is_cpufreq_supported() {
            println!("CPU frequency scaling not supported, skipping cache operations test");
            return;
        }

        // Test cache initialization
        let init_result = cpufreq_init(false);
        if init_result.is_err() {
            println!("Failed to initialize cache: {}", init_result.unwrap_err());
            return;
        }

        let cpu_count = init_result.unwrap();
        println!("Cache initialized with {} CPUs", cpu_count);

        // Test cache statistics
        let stats = get_cache_stats();
        println!("Cache stats after initialization:");
        println!("  Total CPUs: {}", stats.total_cpus);
        println!("  Total policies: {}", stats.total_policies);
        println!("  Initialized: {}", stats.initialized);
        println!("  CPUs per policy: {:?}", stats.cpus_per_policy);

        assert!(stats.initialized, "Cache should be initialized");
        assert!(stats.total_cpus > 0, "Should have at least one CPU in cache");
        assert!(stats.total_policies > 0, "Should have at least one policy");
        assert_eq!(stats.total_cpus, cpu_count, "CPU count should match initialization result");

        // Test cached info retrieval
        let cached_info = get_cached_cpufreq_info();
        assert_eq!(cached_info.len(), stats.total_cpus, "Cached info count should match stats");

        // Test cache validation
        match validate_cache() {
            Ok(warnings) => {
                if warnings.is_empty() {
                    println!("Cache validation passed with no warnings");
                } else {
                    println!("Cache validation completed with {} warnings:", warnings.len());
                    for warning in &warnings {
                        println!("  {}", warning);
                    }
                }
            }
            Err(e) => {
                println!("Cache validation failed: {}", e);
                panic!("Cache validation should not fail when cache is properly initialized");
            }
        }

        // Test cache refresh
        match refresh_cache() {
            Ok(updated_count) => {
                println!("Cache refresh completed, updated {} entries", updated_count);

                // Test that stats remain consistent after refresh
                let stats_after_refresh = get_cache_stats();
                assert_eq!(stats.total_cpus, stats_after_refresh.total_cpus);
                assert_eq!(stats.total_policies, stats_after_refresh.total_policies);
                assert!(stats_after_refresh.initialized);
            }
            Err(e) => {
                println!("Cache refresh failed: {}", e);
                panic!("Cache refresh should not fail when cache is properly initialized");
            }
        }
    }

    /// Test batch frequency info retrieval
    #[test]
    fn test_batch_freq_info_retrieval() {
        if !is_cpufreq_supported() {
            println!("CPU frequency scaling not supported, skipping batch retrieval test");
            return;
        }

        // Initialize cache first
        if let Err(e) = cpufreq_init(false) {
            println!("Failed to initialize cache: {}", e);
            return;
        }

        // Create a cpumask for testing
        let mut test_mask = Cpumask::new();

        // Add first 4 CPUs to the mask
        for cpu_id in 0..4 {
            let _ = test_mask.set_cpu(cpu_id);
        }

        println!("Testing batch frequency info retrieval for CPUs: 0,1,2,3");

        match get_cpufreq_info(&test_mask) {
            Ok(result) => {
                println!("Batch retrieval successful:");
                println!("  Successful CPUs: {}", result.info.len());
                println!("  Failed CPUs: {}", result.errors.len());

                if result.is_all_success() {
                    println!("All CPUs processed successfully");
                } else if result.is_all_failure() {
                    println!("All CPUs failed - this might indicate system limitations");
                } else if result.is_partial_success() {
                    println!("Partial success - some CPUs processed");
                }

                // Validate successful results
                for (cpu_id, info) in &result.info {
                    println!("CPU {}: policy={}, governor={}, freq={} kHz",
                        cpu_id, info.policy_id, info.governor, info.current_freq);

                    // Basic validation
                    assert!(info.current_freq >= info.min_freq);
                    assert!(info.current_freq <= info.max_freq);
                    assert!(!info.governor.is_empty());
                    assert!(!info.available_governors.is_empty());
                }

                // Log errors for failed CPUs
                for (cpu_id, error) in &result.errors {
                    println!("CPU {} failed: {}", cpu_id, error);
                }

                // We should have processed at least some CPUs
                assert!(result.info.len() > 0 || result.errors.len() > 0,
                    "Should have processed at least one CPU");
            }
            Err(e) => {
                println!("Batch frequency info retrieval failed: {}", e);
                // This might be expected if no CPUs support frequency scaling
                if e.to_string().contains("not supported") ||
                   e.to_string().contains("Failed to get frequency info for any CPU") {
                    println!("No CPUs support frequency scaling, which might be expected");
                } else {
                    panic!("Unexpected error in batch retrieval: {}", e);
                }
            }
        }
    }

    /// Test error handling for invalid operations
    #[test]
    fn test_error_handling() {
        // Test operations when cache is not initialized
        assert!(!is_cache_initialized(), "Cache should not be initialized at test start");

        // Test get_policy_id without cache
        match get_policy_id(0) {
            Ok(policy_id) => {
                println!("Got policy ID {} for CPU 0 without cache", policy_id);
                // This should work by reading from filesystem
            }
            Err(e) => {
                println!("Could not get policy ID without cache: {}", e);
                // This might fail if CPU 0 doesn't exist or support frequency scaling
            }
        }

        // Test get_current_governor without cache
        match get_current_governor(0) {
            Ok(governor) => {
                println!("Got governor '{}' for policy 0 without cache", governor);
            }
            Err(e) => {
                println!("Could not get governor without cache: {}", e);
            }
        }

        // Test validate_cache when not initialized
        match validate_cache() {
            Ok(_) => panic!("validate_cache should fail when cache not initialized"),
            Err(e) => {
                println!("Expected error from validate_cache: {}", e);
                assert!(e.to_string().contains("not initialized"));
            }
        }

        // Test refresh_cache when not initialized
        match refresh_cache() {
            Ok(_) => panic!("refresh_cache should fail when cache not initialized"),
            Err(e) => {
                println!("Expected error from refresh_cache: {}", e);
                assert!(e.to_string().contains("not initialized"));
            }
        }

        // Test set_cpufreq_policy when cache not initialized
        let mut test_mask = Cpumask::new();
        let _ = test_mask.set_cpu(0);

        match set_cpufreq_policy(&test_mask, CpuFreqPolicy::Performance) {
            Ok(_) => panic!("set_cpufreq_policy should fail when cache not initialized"),
            Err(e) => {
                println!("Expected error from set_cpufreq_policy: {}", e);
                assert!(e.to_string().contains("not initialized"));
            }
        }

        // Test get_cpufreq_info when cache not initialized (should work by reading filesystem)
        match get_cpufreq_info(&test_mask) {
            Ok(result) => {
                println!("get_cpufreq_info worked without cache initialization (filesystem fallback)");
                println!("Processed {} CPUs successfully, {} failed", result.info.len(), result.errors.len());

                // This should work because get_cpufreq_info uses get_cpu_freq_info which reads from filesystem
                if result.is_all_success() {
                    println!("All CPUs processed successfully using filesystem fallback");
                } else if result.is_partial_success() {
                    println!("Partial success - some CPUs processed using filesystem fallback");
                } else if result.is_all_failure() {
                    println!("All CPUs failed - this might be expected if CPUs don't support frequency scaling");
                }
            }
            Err(e) => {
                println!("get_cpufreq_info failed without cache: {}", e);
                // This might fail if the system doesn't support frequency scaling at all
                if e.to_string().contains("not supported") {
                    println!("System doesn't support frequency scaling, which is expected");
                } else {
                    println!("Unexpected error in get_cpufreq_info");
                }
            }
        }

        // Test with invalid CPU IDs
        match get_policy_id(9999) {
            Ok(_) => println!("Surprisingly got policy ID for invalid CPU 9999"),
            Err(e) => {
                println!("Expected error for invalid CPU ID 9999: {}", e);
                // This should fail
            }
        }

        // Test with invalid policy IDs
        match get_available_governors(9999) {
            Ok(_) => println!("Surprisingly got governors for invalid policy 9999"),
            Err(e) => {
                println!("Expected error for invalid policy ID 9999: {}", e);
                // This should fail
            }
        }
    }

    /// Test system capability detection
    #[test]
    fn test_system_capability_detection() {
        let is_supported = is_cpufreq_supported();
        println!("CPU frequency scaling support detected: {}", is_supported);

        if is_supported {
            println!("System supports CPU frequency scaling");

            // Verify that the sysfs path exists
            assert!(std::path::Path::new("/sys/devices/system/cpu/cpufreq").exists());

            // Test that we can at least read the CPU directory
            match std::fs::read_dir("/sys/devices/system/cpu") {
                Ok(entries) => {
                    let cpu_entries: Vec<_> = entries
                        .filter_map(|e| e.ok())
                        .filter(|e| {
                            e.file_name().to_string_lossy().starts_with("cpu") &&
                            e.file_name().to_string_lossy().chars().nth(3).map_or(false, |c| c.is_digit(10))
                        })
                        .collect();

                    println!("Found {} CPU entries in /sys/devices/system/cpu", cpu_entries.len());
                    assert!(!cpu_entries.is_empty(), "Should find at least one CPU entry");
                }
                Err(e) => {
                    println!("Could not read CPU directory: {}", e);
                    // This might fail due to permissions
                }
            }
        } else {
            println!("System does not support CPU frequency scaling");

            // Verify that the sysfs path does not exist
            assert!(!std::path::Path::new("/sys/devices/system/cpu/cpufreq").exists());
        }

        // Test max CPU number (should be 0 initially)
        let max_cpu = get_max_cpu_nr();
        println!("Current max CPU number: {}", max_cpu);
        assert_eq!(max_cpu, 0, "Max CPU number should be 0 when not initialized");
    }
}

/// Represents available CPU frequency scaling governors
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuFreqPolicy {
    /// Performance governor - sets CPU to maximum frequency
    Performance,
    /// Powersave governor - sets CPU to minimum frequency
    Powersave,
    /// Ondemand governor - dynamically scales frequency based on load
    Ondemand,
    /// Conservative governor - gradually scales frequency based on load
    Conservative,
    /// Schedutil governor - uses scheduler information to scale frequency
    Schedutil,
    /// Userspace governor - allows userspace control of frequency
    Userspace,
}

impl CpuFreqPolicy {
    /// Convert the enum to its string representation
    pub fn as_str(&self) -> &'static str {
        match self {
            CpuFreqPolicy::Performance => "performance",
            CpuFreqPolicy::Powersave => "powersave",
            CpuFreqPolicy::Ondemand => "ondemand",
            CpuFreqPolicy::Conservative => "conservative",
            CpuFreqPolicy::Schedutil => "schedutil",
            CpuFreqPolicy::Userspace => "userspace",
        }
    }

    /// Try to convert a string to a CpuFreqPolicy
    pub fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().trim() {
            "performance" => Ok(CpuFreqPolicy::Performance),
            "powersave" => Ok(CpuFreqPolicy::Powersave),
            "ondemand" => Ok(CpuFreqPolicy::Ondemand),
            "conservative" => Ok(CpuFreqPolicy::Conservative),
            "schedutil" => Ok(CpuFreqPolicy::Schedutil),
            "userspace" => Ok(CpuFreqPolicy::Userspace),
            _ => Err(anyhow!("Unknown CPU frequency policy: {}", s)),
        }
    }
}

/// Struct representing CPU frequency information
#[derive(Debug, Clone)]
pub struct CpuFreqInfo {
    /// The policy ID this CPU belongs to
    pub policy_id: usize,
    /// Current frequency in kHz
    pub current_freq: u64,
    /// Minimum frequency in kHz
    pub min_freq: u64,
    /// Maximum frequency in kHz
    pub max_freq: u64,
    /// Current scaling governor
    pub governor: String,
    /// Available scaling governors
    pub available_governors: Vec<String>,
}

/// Struct for storing local CPU frequency information and caching policy data
#[derive(Debug, Clone)]
pub struct CpuFreqCache {
    /// CPU ID
    pub cpu_id: usize,
    /// The policy ID this CPU belongs to
    pub policy_id: usize,
    /// Current governor
    pub curr_governor: String,
    /// Previous governor (before any changes)
    pub old_governor: String,
}

impl CpuFreqCache {
    /// Create a new CpuFreqCache for a specific CPU
    pub fn new(cpu_id: usize) -> Result<Self> {
        if !is_cpufreq_supported() {
            return Err(anyhow!("CPU frequency scaling not supported on this system"));
        }

        let policy_id = read_policy_id(cpu_id)?;
        let governor = read_current_governor(policy_id)?;

        Ok(Self {
            cpu_id,
            policy_id,
            curr_governor: governor.clone(),
            old_governor: governor,
        })
    }

    /// Update the current governor
    fn update_governor(&mut self, new_governor: &str) {
        self.old_governor = std::mem::replace(
            &mut self.curr_governor,
            new_governor.to_string()
        );
    }
}

/// Result of setting CPU frequency policy
#[derive(Debug)]
pub struct SetPolicyResult {
    /// Number of CPUs successfully processed
    pub success_count: usize,
    /// Map of CPU IDs to errors for failed operations
    pub errors: HashMap<usize, anyhow::Error>,
}

impl SetPolicyResult {
    /// Returns true if all operations were successful
    pub fn is_all_success(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns true if all operations failed
    pub fn is_all_failure(&self) -> bool {
        self.success_count == 0 && !self.errors.is_empty()
    }

    /// Returns true if some operations succeeded and some failed
    pub fn is_partial_success(&self) -> bool {
        self.success_count > 0 && !self.errors.is_empty()
    }
}

/// Result of getting CPU frequency information
#[derive(Debug)]
pub struct GetFreqInfoResult {
    /// Map of CPU IDs to frequency information for successful operations
    pub info: HashMap<usize, CpuFreqInfo>,
    /// Map of CPU IDs to errors for failed operations
    pub errors: HashMap<usize, anyhow::Error>,
}

impl GetFreqInfoResult {
    /// Returns true if all operations were successful
    pub fn is_all_success(&self) -> bool {
        self.errors.is_empty()
    }

    /// Returns true if all operations failed
    pub fn is_all_failure(&self) -> bool {
        self.info.is_empty() && !self.errors.is_empty()
    }

    /// Returns true if some operations succeeded and some failed
    pub fn is_partial_success(&self) -> bool {
        !self.info.is_empty() && !self.errors.is_empty()
    }
}

/// Initialize the CPU frequency manager and build the cache
///
/// This function will scan all available CPUs and build a cache of their
/// frequency information. This cache will be used by other functions to
/// avoid redundant system calls.
///
/// # Arguments
///
/// * `force` - If true, reinitialize even if already initialized
///
/// Returns the number of CPUs successfully cached.
pub fn cpufreq_init(force: bool) -> Result<usize> {
    if !is_cpufreq_supported() {
        return Err(anyhow!("CPU frequency scaling not supported on this system"));
    }

    CPU_FREQ_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();

        // Check if already initialized
        if cache.is_initialized() && !force {
            return Ok(cache.len());
        }

        // Clear existing cache
        cache.clear();

        // 局部变量跟踪最大CPU ID
        let mut local_max_cpu_nr = 0;

        // Get all available CPUs
        let cpu_paths = fs::read_dir("/sys/devices/system/cpu")
            .context("Failed to read CPU directory")?;

        // Scan all CPU directories and build cache
        for entry in cpu_paths {
            let entry = match entry {
                Ok(e) => e,
                Err(_) => continue,
            };

            let name = entry.file_name();
            let name_str = name.to_string_lossy();

            // Only process directories that match the pattern "cpuN"
            if let Some(cpu_id_str) = name_str.strip_prefix("cpu") {
                if let Ok(cpu_id) = cpu_id_str.parse::<usize>() {
                    // 更新最大CPU ID
                    if cpu_id > local_max_cpu_nr {
                        local_max_cpu_nr = cpu_id;
                    }

                    match CpuFreqCache::new(cpu_id) {
                        Ok(cache_entry) => {
                            cache.insert_cache(cpu_id, cache_entry);
                        },
                        Err(_) => {
                            // Skip CPUs that don't support frequency scaling
                            continue;
                        }
                    }
                }
            }
        }

        MAX_CPU_NR.store(local_max_cpu_nr, Ordering::SeqCst);

        let count = cache.len();
        if count == 0 {
            return Err(anyhow!("No CPUs with frequency scaling support found"));
        }

        cache.set_initialized(true);
        Ok(count)
    })
}

pub fn get_max_cpu_nr() -> usize {
    MAX_CPU_NR.load(Ordering::SeqCst)
}

/// Check if CPU frequency scaling is supported on the system
/// Check if CPU frequency scaling is supported on the system
pub fn is_cpufreq_supported() -> bool {
    let cpufreq_path = Path::new("/sys/devices/system/cpu/cpufreq");

    // Check if the directory exists
    if !cpufreq_path.exists() {
        return false;
    }

    // Check if the directory contains any policy entries
    if let Ok(entries) = fs::read_dir(cpufreq_path) {
        // Check if there's at least one policy directory (policy0, policy1, etc.)
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("policy") {
                return true;
            }
        }
    }

    false
}


/// Check if the cache has been initialized
pub fn is_cache_initialized() -> bool {
    CPU_FREQ_CACHE.with(|cache| {
        cache.borrow().is_initialized()
    })
}

/// Read the policy ID for a specific CPU from sysfs
fn read_policy_id(cpu_id: usize) -> Result<usize> {
    // First try reading the related_cpus or affected_cpus to determine policy
    let cpufreq_path = format!("/sys/devices/system/cpu/cpu{}/cpufreq", cpu_id);

    if !Path::new(&cpufreq_path).exists() {
        return Err(anyhow!("CPU {} does not support frequency scaling", cpu_id));
    }

    // Try to read the symlink target to extract policy ID
    let cpufreq_link = Path::new(&cpufreq_path);
    if let Ok(target) = fs::read_link(cpufreq_link) {
        let target_str = target.to_string_lossy();

        // Extract policy number from path like "../../cpufreq/policy0"
        for component in target_str.split('/') {
            if let Some(policy_str) = component.strip_prefix("policy") {
                if let Ok(policy_id) = policy_str.parse::<usize>() {
                    return Ok(policy_id);
                }
            }
        }
    }

    // Fallback: read related_cpus and find the minimum CPU ID as policy ID
    let related_cpus_path = format!("{}/related_cpus", cpufreq_path);
    if let Ok(contents) = fs::read_to_string(&related_cpus_path) {
        let cpus: Vec<usize> = contents
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();

        if let Some(&min_cpu) = cpus.iter().min() {
            return Ok(min_cpu);
        }
    }

    // Last resort: assume policy ID equals CPU ID
    Ok(cpu_id)
}

/// Get the policy ID for a specific CPU (using cache if available)
pub fn get_policy_id(cpu_id: usize) -> Result<usize> {
    CPU_FREQ_CACHE.with(|cache| {
        let cache = cache.borrow();

        if let Some(cache_entry) = cache.get_cache(cpu_id) {
            return Ok(cache_entry.policy_id);
        }

        // If not in cache, read from filesystem
        read_policy_id(cpu_id)
    })
}

/// Read the available scaling governors for a specific policy from sysfs
fn read_available_governors(policy_id: usize) -> Result<Vec<String>> {
    let path = format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_available_governors",
        policy_id
    );

    let contents = fs::read_to_string(&path)
        .context(format!("Failed to read available governors from {}", path))?;

    Ok(contents
        .trim()
        .split_whitespace()
        .map(String::from)
        .collect())
}

/// Get the available scaling governors for a specific policy
pub fn get_available_governors(policy_id: usize) -> Result<Vec<String>> {
    read_available_governors(policy_id)
}

/// Read the current scaling governor for a specific policy from sysfs
fn read_current_governor(policy_id: usize) -> Result<String> {
    let path = format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_governor",
        policy_id
    );

    let contents = fs::read_to_string(&path)
        .context(format!("Failed to read current governor from {}", path))?;

    Ok(contents.trim().to_string())
}

/// Get the current scaling governor for a specific policy (using cache if available)
pub fn get_current_governor(policy_id: usize) -> Result<String> {
    CPU_FREQ_CACHE.with(|cache| {
        let cache = cache.borrow();

        // Find any CPU with this policy ID in the cache
        if let Some(cpus) = cache.get_cpus_for_policy(policy_id) {
            if let Some(&cpu_id) = cpus.first() {
                if let Some(cache_entry) = cache.get_cache(cpu_id) {
                    return Ok(cache_entry.curr_governor.clone());
                }
            }
        }

        // If not in cache, read from filesystem
        read_current_governor(policy_id)
    })
}

/// Read a frequency value from a file (in kHz)
fn read_freq_from_file(path: &str) -> Result<u64> {
    let contents = fs::read_to_string(path)
        .context(format!("Failed to read frequency from {}", path))?;

    contents
        .trim()
        .parse::<u64>()
        .context(format!("Failed to parse frequency value from {}", path))
}

/// Get the current frequency for a specific policy (in kHz)
pub fn get_current_freq(policy_id: usize) -> Result<u64> {
    let path = format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_cur_freq",
        policy_id
    );
    read_freq_from_file(&path)
}

/// Get the minimum frequency for a specific policy (in kHz)
pub fn get_min_freq(policy_id: usize) -> Result<u64> {
    let path = format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_min_freq",
        policy_id
    );
    read_freq_from_file(&path)
}

/// Get the maximum frequency for a specific policy (in kHz)
pub fn get_max_freq(policy_id: usize) -> Result<u64> {
    let path = format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_max_freq",
        policy_id
    );
    read_freq_from_file(&path)
}

/// Get comprehensive frequency information for a specific CPU
pub fn get_cpu_freq_info(cpu_id: usize) -> Result<CpuFreqInfo> {
    if !is_cpufreq_supported() {
        return Err(anyhow!("CPU frequency scaling not supported on this system"));
    }

    // Get policy ID (from cache or filesystem)
    let policy_id = get_policy_id(cpu_id)?;

    // Get current governor
    let governor = get_current_governor(policy_id)?;

    // Get available governors
    let available_governors = get_available_governors(policy_id)?;

    // Get frequency information
    let current_freq = get_current_freq(policy_id)?;
    let min_freq = get_min_freq(policy_id)?;
    let max_freq = get_max_freq(policy_id)?;

    Ok(CpuFreqInfo {
        policy_id,
        current_freq,
        min_freq,
        max_freq,
        governor,
        available_governors,
    })
}

/// Update the governor in the cache for all CPUs belonging to a specific policy
fn update_cache_for_policy(policy_id: usize, new_governor: &str) {
    CPU_FREQ_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();

        // Get all CPUs for this policy
        if let Some(cpu_ids) = cache.get_cpus_for_policy(policy_id).cloned() {
            for cpu_id in cpu_ids {
                if let Some(cache_entry) = cache.get_cache_mut(cpu_id) {
                    cache_entry.update_governor(new_governor);
                }
            }
        }
    });
}

/// Write the scaling governor for a specific policy to sysfs
fn write_governor(policy_id: usize, governor: &str) -> Result<()> {
    let path = PathBuf::from(format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_governor",
        policy_id
    ));

    let mut file = File::create(&path)
        .context(format!("Failed to open governor file for policy {}", policy_id))?;

    file.write_all(governor.as_bytes())
        .context(format!("Failed to write governor for policy {}", policy_id))?;

    Ok(())
}

/// Set the scaling governor for a specific policy
fn set_policy_governor(policy_id: usize, policy: CpuFreqPolicy) -> Result<()> {
    let path = PathBuf::from(format!(
        "/sys/devices/system/cpu/cpufreq/policy{}/scaling_governor",
        policy_id
    ));

    if !path.exists() {
        return Err(anyhow!(
            "CPU frequency scaling not available for policy {}",
            policy_id
        ));
    }

    let target_governor = policy.as_str();

    // Read current governor from filesystem (not cache) to ensure accuracy
    let current_governor = read_current_governor(policy_id)?;

    // If already set to the target governor, just update cache and return
    if current_governor == target_governor {
        update_cache_for_policy(policy_id, target_governor);
        return Ok(());
    }

    // Check if the requested policy is available
    let available_governors = read_available_governors(policy_id)?;
    if !available_governors.iter().any(|g| g == target_governor) {
        return Err(anyhow!(
            "Governor '{}' not available for policy {}. Available governors: {}",
            target_governor,
            policy_id,
            available_governors.join(", ")
        ));
    }

    // Write the new governor
    write_governor(policy_id, target_governor)?;

    // Update the cache
    update_cache_for_policy(policy_id, target_governor);

    Ok(())
}

/// Set the scaling governor for all CPUs in the given cpumask
///
/// This function will set the frequency scaling governor for all CPUs specified
/// in the cpumask. If multiple CPUs share the same policy, the governor will only
/// be set once for that policy.
///
/// Returns a SetPolicyResult containing information about successful and failed operations.
pub fn set_cpufreq_policy(cpumask: &Cpumask, policy: CpuFreqPolicy) -> Result<SetPolicyResult> {

    if !is_cache_initialized() {
        return Err(anyhow!(
            "CPU frequency cache not initialized. Call cpufreq_init() first"
        ));
    }

    let mut success_count = 0;
    let mut errors = HashMap::new();
    let mut processed_policies = HashSet::new();

    // Collect policy information for all CPUs in the mask
    let cpu_policy_map: Vec<(usize, usize)> = CPU_FREQ_CACHE.with(|cache| {
        let cache = cache.borrow();
        cpumask
            .iter()
            .filter_map(|cpu_id| {
                cache.get_cache(cpu_id)
                    .map(|cache_entry| (cpu_id, cache_entry.policy_id))
            })
            .collect()
    });

    // Process each unique policy
    for (cpu_id, policy_id) in cpu_policy_map {
        // Skip if we've already processed this policy
        if processed_policies.contains(&policy_id) {
            success_count += 1;
            continue;
        }

        // Try to set the governor for this policy
        match set_policy_governor(policy_id, policy) {
            Ok(_) => {
                processed_policies.insert(policy_id);
                success_count += 1;
            },
            Err(e) => {
                errors.insert(cpu_id, e);
            },
        }
    }

    let result = SetPolicyResult {
        success_count,
        errors,
    };

    // If all operations failed, return an error
    if result.is_all_failure() {
        let error_msgs: Vec<String> = result
            .errors
            .iter()
            .map(|(cpu_id, e)| format!("CPU {}: {}", cpu_id, e))
            .collect();

        return Err(anyhow!(
            "Failed to set frequency policy for any CPU: {}",
            error_msgs.join("; ")
        ));
    }

    Ok(result)
}

/// Get frequency information for all CPUs in the given cpumask
///
/// Returns a GetFreqInfoResult containing information about successful and failed operations.
pub fn get_cpufreq_info(cpumask: &Cpumask) -> Result<GetFreqInfoResult> {
    if !is_cpufreq_supported() {
        return Err(anyhow!("CPU frequency scaling not supported on this system"));
    }

    let mut info = HashMap::new();
    let mut errors = HashMap::new();

    for cpu_id in cpumask.iter() {
        match get_cpu_freq_info(cpu_id) {
            Ok(cpu_info) => {
                info.insert(cpu_id, cpu_info);
            },
            Err(e) => {
                errors.insert(cpu_id, e);
            },
        }
    }

    let result = GetFreqInfoResult { info, errors };

    // If all operations failed, return an error
    if result.is_all_failure() {
        let error_msgs: Vec<String> = result
            .errors
            .iter()
            .map(|(cpu_id, e)| format!("CPU {}: {}", cpu_id, e))
            .collect();

        return Err(anyhow!(
            "Failed to get frequency info for any CPU: {}",
            error_msgs.join("; ")
        ));
    }

    Ok(result)
}

/// Get a copy of the current CPU frequency cache
///
/// Returns a HashMap mapping CPU IDs to their cache entries.
pub fn get_cached_cpufreq_info() -> HashMap<usize, CpuFreqCache> {
    CPU_FREQ_CACHE.with(|cache| {
        cache.borrow().cpu_to_cache.clone()
    })
}

/// Refresh the cache by re-reading governor information from sysfs
///
/// This function will update the cache with the current governor settings
/// from the filesystem. It's useful if external processes may have changed
/// the governor settings.
///
/// Returns the number of cache entries updated.
pub fn refresh_cache() -> Result<usize> {
    if !is_cache_initialized() {
        return Err(anyhow!("Cache not initialized. Call cpufreq_init() first"));
    }

    CPU_FREQ_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();

        let mut updated = 0;
        let cpu_ids: Vec<usize> = cache.cpu_to_cache.keys().copied().collect();

        for cpu_id in cpu_ids {
            if let Some(cache_entry) = cache.get_cache_mut(cpu_id) {
                match read_current_governor(cache_entry.policy_id) {
                    Ok(actual_governor) => {
                        if actual_governor != cache_entry.curr_governor {
                            cache_entry.update_governor(&actual_governor);
                            updated += 1;
                        }
                    },
                    Err(_) => {
                        // Skip CPUs where we can't read the governor
                        continue;
                    }
                }
            }
        }

        Ok(updated)
    })
}

/// Validate the cache against the actual filesystem state
///
/// Returns a list of warnings for any discrepancies found.
pub fn validate_cache() -> Result<Vec<String>> {
    if !is_cache_initialized() {
        return Err(anyhow!("Cache not initialized. Call cpufreq_init() first"));
    }

    CPU_FREQ_CACHE.with(|cache| {
        let cache = cache.borrow();

        let mut warnings = Vec::new();

        for (cpu_id, cache_entry) in cache.cpu_to_cache.iter() {
            match read_current_governor(cache_entry.policy_id) {
                Ok(actual_governor) => {
                    if actual_governor != cache_entry.curr_governor {
                        warnings.push(format!(
                            "CPU {}: cached governor '{}' != actual governor '{}'",
                            cpu_id, cache_entry.curr_governor, actual_governor
                        ));
                    }
                },
                Err(e) => {
                    warnings.push(format!(
                        "CPU {}: failed to read actual governor: {}",
                        cpu_id, e
                    ));
                }
            }
        }

        Ok(warnings)
    })
}

/// Get statistics about the cache
#[derive(Debug)]
pub struct CacheStats {
    /// Total number of CPUs in cache
    pub total_cpus: usize,
    /// Number of unique policies
    pub total_policies: usize,
    /// Map from policy ID to number of CPUs
    pub cpus_per_policy: HashMap<usize, usize>,
    /// Whether cache is initialized
    pub initialized: bool,
}

/// Get statistics about the current cache state
pub fn get_cache_stats() -> CacheStats {
    CPU_FREQ_CACHE.with(|cache| {
        let cache = cache.borrow();

        let mut cpus_per_policy = HashMap::new();
        for cache_entry in cache.cpu_to_cache.values() {
            *cpus_per_policy.entry(cache_entry.policy_id).or_insert(0) += 1;
        }

        CacheStats {
            total_cpus: cache.cpu_to_cache.len(),
            total_policies: cpus_per_policy.len(),
            cpus_per_policy,
            initialized: cache.initialized,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_policy_conversions() {
        assert_eq!(CpuFreqPolicy::Performance.as_str(), "performance");
        assert_eq!(CpuFreqPolicy::Powersave.as_str(), "powersave");
        assert_eq!(CpuFreqPolicy::Ondemand.as_str(), "ondemand");

        assert_eq!(
            CpuFreqPolicy::from_str("performance").unwrap(),
            CpuFreqPolicy::Performance
        );
        assert_eq!(
            CpuFreqPolicy::from_str("POWERSAVE").unwrap(),
            CpuFreqPolicy::Powersave
        );
        assert_eq!(
            CpuFreqPolicy::from_str(" ondemand ").unwrap(),
            CpuFreqPolicy::Ondemand
        );

        assert!(CpuFreqPolicy::from_str("invalid").is_err());
    }

    #[test]
    fn test_cpu_freq_cache() {
        let cache = CpuFreqCache {
            cpu_id: 0,
            policy_id: 0,
            curr_governor: "performance".to_string(),
            old_governor: "ondemand".to_string(),
        };

        assert_eq!(cache.cpu_id, 0);
        assert_eq!(cache.policy_id, 0);
        assert_eq!(cache.curr_governor, "performance");
        assert_eq!(cache.old_governor, "ondemand");
    }

    #[test]
    fn test_set_policy_result() {
        let result = SetPolicyResult {
            success_count: 4,
            errors: HashMap::new(),
        };
        assert!(result.is_all_success());
        assert!(!result.is_all_failure());
        assert!(!result.is_partial_success());

        let mut errors = HashMap::new();
        errors.insert(0, anyhow!("test error"));
        let result = SetPolicyResult {
            success_count: 0,
            errors,
        };
        assert!(!result.is_all_success());
        assert!(result.is_all_failure());
        assert!(!result.is_partial_success());

        let mut errors = HashMap::new();
        errors.insert(0, anyhow!("test error"));
        let result = SetPolicyResult {
            success_count: 2,
            errors,
        };
        assert!(!result.is_all_success());
        assert!(!result.is_all_failure());
        assert!(result.is_partial_success());
    }

    #[test]
    fn test_cache_manager() {
        let mut manager = CpuFreqCacheManager::new();
        assert_eq!(manager.len(), 0);
        assert!(!manager.is_initialized());

        let cache = CpuFreqCache {
            cpu_id: 0,
            policy_id: 0,
            curr_governor: "performance".to_string(),
            old_governor: "ondemand".to_string(),
        };

        manager.insert_cache(0, cache);
        assert_eq!(manager.len(), 1);
        assert!(manager.get_cache(0).is_some());
        assert!(manager.get_cpus_for_policy(0).is_some());

        manager.set_initialized(true);
        assert!(manager.is_initialized());

        manager.clear();
        assert_eq!(manager.len(), 0);
        assert!(!manager.is_initialized());
    }
}
