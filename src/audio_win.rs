//! Windows audio backend: enumerates output devices through WASAPI (`IMMDeviceEnumerator`),
//! watches for default-device changes (`IMMNotificationClient`) and switches the default with
//! the undocumented `IPolicyConfig` interface — the same one SoundSwitch and NirCmd use. There
//! is no supported API for changing the default output.

#![allow(non_snake_case)] // COM method names

use crate::dongle::{parse_usb_ids, DongleId, DongleNames};
use crate::event::Event;
use crate::switcher::{pick_output, AudioBackend, Device};
use std::ffi::c_void;
use std::iter::once;
use std::sync::mpsc::Sender;
use windows::core::{implement, interface, IUnknown, IUnknown_Vtbl, Result, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IDeviceTopology, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

/// `CLSID_PolicyConfigClient`.
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Undocumented `IPolicyConfig` (Windows 7 and later). Only `SetDefaultEndpoint` is called; the
/// other methods exist solely to keep the vtable slots in the right order, so their parameter
/// types are deliberately loose.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut c_void) -> HRESULT;
    unsafe fn GetDeviceFormat(&self, device: PCWSTR, default: i32, format: *mut *mut c_void) -> HRESULT;
    unsafe fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
    unsafe fn SetDeviceFormat(&self, device: PCWSTR, endpoint: *mut c_void, mix: *mut c_void) -> HRESULT;
    unsafe fn GetProcessingPeriod(&self, device: PCWSTR, default: i32, default_period: *mut i64, min_period: *mut i64) -> HRESULT;
    unsafe fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn GetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn SetShareMode(&self, device: PCWSTR, mode: *mut c_void) -> HRESULT;
    unsafe fn GetPropertyValue(&self, device: PCWSTR, key: *const c_void, value: *mut c_void) -> HRESULT;
    unsafe fn SetPropertyValue(&self, device: PCWSTR, key: *const c_void, value: *mut c_void) -> HRESULT;
    unsafe fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    unsafe fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

/// Forwards endpoint notifications to the main loop. Callbacks arrive on arbitrary COM threads,
/// so they only post an event; all real work happens on the main thread.
#[implement(IMMNotificationClient)]
struct Notifier {
    tx: Sender<Event>,
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        let _ = self.tx.send(Event::DevicesChanged);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        let _ = self.tx.send(Event::DevicesChanged);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        let _ = self.tx.send(Event::DevicesChanged);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        // Windows sends one notification per role; the console role is enough to know.
        if flow == eRender && role == eConsole {
            let _ = self.tx.send(Event::DefaultChanged);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

pub struct WinAudio {
    enumerator: IMMDeviceEnumerator,
    policy: IPolicyConfig,
    /// Which endpoint name belongs to which dongle.
    names: DongleNames,
    _client: Option<IMMNotificationClient>,
}

impl WinAudio {
    /// Initialises COM for the calling thread (multithreaded apartment) and connects to the
    /// audio services. Keep the returned value on that thread.
    pub fn new(names: DongleNames) -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let policy: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
            Ok(Self { enumerator, policy, names, _client: None })
        }
    }

    /// The USB ids behind the output with this id (for diagnostics), if they can be found.
    pub fn usb_ids_of(&self, id: &str) -> Option<(u16, u16)> {
        let wide: Vec<u16> = id.encode_utf16().chain(once(0)).collect();
        let dev = unsafe { self.enumerator.GetDevice(PCWSTR(wide.as_ptr())) }.ok()?;
        connected_device(&dev).and_then(|id| parse_usb_ids(&id))
    }

    /// Start posting default-device and device-list changes to `tx`.
    pub fn watch(&mut self, tx: Sender<Event>) -> Result<()> {
        let client: IMMNotificationClient = Notifier { tx }.into();
        unsafe { self.enumerator.RegisterEndpointNotificationCallback(&client)? };
        self._client = Some(client);
        Ok(())
    }

    fn list_devices(&self) -> Vec<Device> {
        unsafe {
            let Ok(collection) = self.enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return Vec::new();
            };
            let count = collection.GetCount().unwrap_or(0);
            (0..count)
                .filter_map(|i| collection.Item(i).ok())
                .filter_map(|d| self.describe(&d).ok())
                .collect()
        }
    }

    fn describe(&self, dev: &IMMDevice) -> Result<Device> {
        let id = device_id(dev)?;
        let name = friendly_name(dev).unwrap_or_default();
        let behind = connected_device(dev);
        let dongle = self.names.classify(&name, behind.as_deref().and_then(parse_usb_ids));
        // Which dongle of the model: only worth working out for a dongle's own output.
        let unit = dongle.and(behind).and_then(|b| crate::usb_win::composite_unit(&b));
        Ok(Device { id, name, dongle, unit })
    }
}

/// The id of the device behind an output, found by asking the output's device topology which
/// device it is connected to (for a USB headset that is the USB audio interface, whose path
/// contains `vid_xxxx&pid_xxxx`, and whose parent is the dongle itself). `None` when the topology
/// cannot be read.
fn connected_device(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let topology: IDeviceTopology = dev.Activate(CLSCTX_ALL, None).ok()?;
        let connector = topology.GetConnector(0).ok()?;
        let p = connector.GetDeviceIdConnectedTo().ok()?;
        let id = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        Some(id)
    }
}

fn device_id(dev: &IMMDevice) -> Result<String> {
    unsafe {
        let p = dev.GetId()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        Ok(s)
    }
}

fn friendly_name(dev: &IMMDevice) -> Result<String> {
    unsafe {
        let store = dev.OpenPropertyStore(STGM_READ)?;
        let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&value).map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const c_void));
            s
        });
        let _ = PropVariantClear(&mut value);
        text
    }
}

impl AudioBackend for WinAudio {
    fn default_render(&self) -> Option<Device> {
        let dev = unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
        self.describe(&dev).ok()
    }

    fn list(&self) -> Vec<Device> {
        self.list_devices()
    }

    fn find_dongle(&self, id: &DongleId) -> Option<Device> {
        let devices = self.list_devices();
        pick_output(&devices, id).cloned()
    }

    fn first_non_adapter(&self) -> Option<Device> {
        self.list_devices().into_iter().find(|d| d.dongle.is_none())
    }

    fn set_default(&self, id: &str) -> std::result::Result<(), String> {
        let wide: Vec<u16> = id.encode_utf16().chain(once(0)).collect();
        for role in [eConsole, eMultimedia, eCommunications] {
            unsafe { self.policy.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role) }
                .ok()
                .map_err(|e| format!("SetDefaultEndpoint failed: {e}"))?;
        }
        Ok(())
    }
}
