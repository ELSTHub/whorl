//! Windows DPAPI 密钥保护：直接绑定 crypt32.dll / kernel32.dll，避免改动工作区依赖特性。

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::ptr;

use crate::StoreError;

const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
const KEY_ENTROPY: &[u8] = b"whorl.store.v1.2026";

#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CryptProtectData(
        p_data_in: *mut DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *mut DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;

    fn CryptUnprotectData(
        p_data_in: *mut DataBlob,
        ppsz_data_descr: *mut *mut u16,
        p_optional_entropy: *mut DataBlob,
        pv_reserved: *mut c_void,
        p_prompt_struct: *mut c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    fn GetLastError() -> u32;
}

fn empty_blob() -> DataBlob {
    DataBlob {
        cb_data: 0,
        pb_data: ptr::null_mut(),
    }
}

/// 构造只读输入用的 `DATA_BLOB`；Windows API 的入参声明为非 const 指针，但只读取输入。
fn input_blob(data: &[u8], api: &str) -> Result<DataBlob, StoreError> {
    let cb_data = u32::try_from(data.len())
        .map_err(|_| StoreError::KeyProtect(format!("{api}: 输入超过 4 GiB")))?;
    Ok(DataBlob {
        cb_data,
        pb_data: if data.is_empty() {
            ptr::null_mut()
        } else {
            data.as_ptr().cast_mut()
        },
    })
}

/// 复制 DPAPI 分配的输出缓冲区后用 `LocalFree` 释放。
///
/// # Safety
/// `out` 必须是 DPAPI 成功返回的输出 `DATA_BLOB`；非空 `pb_data` 由 `LocalAlloc` 分配。
unsafe fn copy_and_free(out: DataBlob) -> Vec<u8> {
    let result = if out.pb_data.is_null() || out.cb_data == 0 {
        Vec::new()
    } else {
        // SAFETY: DPAPI 保证 pb_data 指向 cb_data 字节的可读缓冲区。
        unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize) }.to_vec()
    };
    if !out.pb_data.is_null() {
        // SAFETY: out.pb_data 由 DPAPI 通过 LocalAlloc 分配，只释放一次。
        let _ = unsafe { LocalFree(out.pb_data.cast::<c_void>()) };
    }
    result
}

/// 用当前 Windows 用户的 DPAPI 保护密钥材料，绑定固定熵 `whorl.store.v1.2026`。
///
/// # Errors
/// `CryptProtectData` 失败时返回 [`StoreError::KeyProtect`]。
pub fn protect_key(plain: &[u8]) -> Result<Vec<u8>, StoreError> {
    let mut input = input_blob(plain, "CryptProtectData")?;
    let mut entropy = input_blob(KEY_ENTROPY, "CryptProtectData")?;
    let mut out = empty_blob();
    // SAFETY: input 与 entropy 在调用期间有效；描述串、保留位、提示结构均为 NULL；
    // out 由 DPAPI 成功后写入并由 copy_and_free 释放。
    let ok = unsafe {
        CryptProtectData(
            &raw mut input,
            ptr::null(),
            &raw mut entropy,
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut out,
        )
    };
    if ok == 0 {
        // SAFETY: 紧接失败的 API 调用读取线程局部错误码。
        let code = unsafe { GetLastError() };
        return Err(StoreError::KeyProtect(format!(
            "CryptProtectData 失败（Win32 错误 {code}）"
        )));
    }
    // SAFETY: ok 非零，out 是 DPAPI 成功返回的缓冲区。
    Ok(unsafe { copy_and_free(out) })
}

/// 用当前 Windows 用户的 DPAPI 解开 [`protect_key`] 产出的密文。
///
/// # Errors
/// 密文为空、`CryptUnprotectData` 失败（损坏、换用户或熵不符）时返回 [`StoreError::KeyProtect`]。
pub fn unprotect_key(blob: &[u8]) -> Result<Vec<u8>, StoreError> {
    if blob.is_empty() {
        return Err(StoreError::KeyProtect(
            "CryptUnprotectData: 密文为空".to_string(),
        ));
    }
    let mut input = input_blob(blob, "CryptUnprotectData")?;
    let mut entropy = input_blob(KEY_ENTROPY, "CryptUnprotectData")?;
    let mut out = empty_blob();
    // SAFETY: input 与 entropy 在调用期间有效；不请求描述串、保留位与提示结构为 NULL；
    // out 由 DPAPI 成功后写入并由 copy_and_free 释放。
    let ok = unsafe {
        CryptUnprotectData(
            &raw mut input,
            ptr::null_mut(),
            &raw mut entropy,
            ptr::null_mut(),
            ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut out,
        )
    };
    if ok == 0 {
        // SAFETY: 紧接失败的 API 调用读取线程局部错误码。
        let code = unsafe { GetLastError() };
        return Err(StoreError::KeyProtect(format!(
            "CryptUnprotectData 失败（Win32 错误 {code}）"
        )));
    }
    // SAFETY: ok 非零，out 是 DPAPI 成功返回的缓冲区。
    Ok(unsafe { copy_and_free(out) })
}
