/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
use os_info::Info;
use std::sync::LazyLock;
/// Some useful constants.
pub struct Constants;

impl Constants {
  /// operating system type
  pub fn os_name() -> String {
    OS_INFO.os_type().to_string()
  }
  /// operating system architecture
  pub fn os_arch() -> String {
    match OS_INFO.architecture() {
      Some(arch) => arch.to_string(),
      None => "unknown".to_string(),
    }
  }
  /// operating system version
  pub fn os_version() -> String {
    OS_INFO.version().to_string()
  }

  /// Cache line size in bytes for prefetch hints. Keep the previous spacing
  /// if the platform does not report a usable line size.
  pub(crate) fn cache_line_size() -> usize {
    static SIZE: LazyLock<usize> = LazyLock::new(|| {
      detect_cache_line_size()
        .filter(|&bytes| bytes >= size_of::<usize>() && bytes.is_power_of_two())
        .unwrap_or(128)
    });
    *SIZE
  }
}
pub(crate) static OS_INFO: LazyLock<Info> = LazyLock::new(os_info::get);

fn detect_cache_line_size() -> Option<usize> {
  cfg_select! {
    target_os = "macos" => {
      let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.cachelinesize"])
        .output().ok()?;
      if !output.status.success() {
        return None;
      }
      std::str::from_utf8(&output.stdout).ok()?.trim().parse().ok()
    }
    any(target_os = "linux", target_os = "android") => {
      use std::fs;
      let caches = fs::read_dir("/sys/devices/system/cpu/cpu0/cache").ok()?;
      caches.flatten().find_map(|entry| {
        let path = entry.path();
        let level = fs::read_to_string(path.join("level")).ok()?;
        let kind = fs::read_to_string(path.join("type")).ok()?;
        if level.trim() != "1" || !matches!(kind.trim(), "Data" | "Unified") {
          return None;
        }
        fs::read_to_string(path.join("coherency_line_size")).ok()?.trim().parse().ok()
      })
    }
    any(target_arch = "x86_64", target_arch = "x86") => {
      #[cfg(target_arch = "x86_64")]
      use std::arch::x86_64::__cpuid;
      #[cfg(target_arch = "x86")]
      use std::arch::x86::__cpuid;
      // CPUID leaf 1 reports the CLFLUSH line size in units of eight bytes.
      let cpu = __cpuid(1);
      (cpu.edx & (1 << 19) != 0).then_some(((cpu.ebx >> 8) & 0xff) as usize * 8)
    }
    _ => { None }
  }
}
