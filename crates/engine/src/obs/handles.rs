//! Propietarios de los objetos de libobs: cada uno suelta su referencia al
//! destruirse. Todos se usan desde el hilo del motor.

use std::ffi::c_char;

use serde_json::Value;
use tramoya_obs_sys as sys;
use tramoya_obs_sys::Obs;

use super::runtime::{cstr, string};

macro_rules! handle {
    ($name:ident, $raw:ident, $release:ident) => {
        pub(super) struct $name {
            obs: &'static Obs,
            ptr: *mut sys::$raw,
        }
        impl $name {
            /// # Safety
            /// `ptr` debe ser nulo o una referencia propia que nadie más soltará.
            pub unsafe fn from_raw(obs: &'static Obs, ptr: *mut sys::$raw) -> Option<Self> {
                (!ptr.is_null()).then_some(Self { obs, ptr })
            }
            pub fn ptr(&self) -> *mut sys::$raw {
                self.ptr
            }
        }
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: la referencia es nuestra y se suelta una sola vez.
                unsafe { (self.obs.$release)(self.ptr) }
            }
        }
    };
}

handle!(Data, obs_data_t, obs_data_release);
handle!(Source, obs_source_t, obs_source_release);
handle!(Encoder, obs_encoder_t, obs_encoder_release);
handle!(Service, obs_service_t, obs_service_release);
handle!(Output, obs_output_t, obs_output_release);
handle!(Properties, obs_properties_t, obs_properties_destroy);

impl Data {
    pub fn new(obs: &'static Obs, value: &Value) -> Self {
        let json = cstr(&value.to_string());
        // SAFETY: la cadena vive durante la llamada; la referencia devuelta es nuestra.
        unsafe { Self::from_raw(obs, (obs.obs_data_create_from_json)(json.as_ptr())) }
            .expect("serde_json produce JSON válido")
    }
}

impl Source {
    pub fn new(obs: &'static Obs, type_id: &str, name: &str, settings: &Value) -> Option<Self> {
        let (id, name, data) = (cstr(type_id), cstr(name), Data::new(obs, settings));
        // SAFETY: cadenas y datos vivos durante la llamada; libobs los copia.
        unsafe {
            // Pide la versión más reciente del tipo («color_source» → «color_source_v3»).
            let latest = (obs.obs_get_latest_input_type_id)(id.as_ptr());
            let id: *const c_char = if latest.is_null() { return None } else { latest };
            Self::from_raw(obs, (obs.obs_source_create_private)(id, name.as_ptr(), data.ptr()))
        }
    }

    pub fn update(&self, settings: &Value) {
        let data = Data::new(self.obs, settings);
        // SAFETY: ambos punteros son válidos.
        unsafe { (self.obs.obs_source_update)(self.ptr, data.ptr()) }
    }

    pub fn settings(&self) -> Value {
        // SAFETY: la referencia de los ajustes es nuestra y la cadena vive con ella.
        unsafe {
            let Some(data) = Data::from_raw(self.obs, (self.obs.obs_source_get_settings)(self.ptr)) else {
                return Value::Null;
            };
            serde_json::from_str(&string((self.obs.obs_data_get_json)(data.ptr()))).unwrap_or_default()
        }
    }

    pub fn size(&self) -> (u32, u32) {
        // SAFETY: puntero válido.
        unsafe { ((self.obs.obs_source_get_width)(self.ptr), (self.obs.obs_source_get_height)(self.ptr)) }
    }

    /// Pulsa un botón de sus propiedades. Devuelve si existe.
    pub fn press(&self, property: &str) -> bool {
        let (obs, name) = (self.obs, cstr(property));
        // SAFETY: las propiedades viven hasta el final de la función y el plugin
        // recibe la fuente a la que pertenecen.
        unsafe {
            let Some(props) = Properties::from_raw(obs, (obs.obs_source_properties)(self.ptr)) else { return false };
            let button = (obs.obs_properties_get)(props.ptr(), name.as_ptr());
            if button.is_null() || (obs.obs_property_get_type)(button) != sys::OBS_PROPERTY_BUTTON {
                return false;
            }
            (obs.obs_property_button_clicked)(button, self.ptr.cast());
            true
        }
    }

    /// Opciones de una propiedad de tipo lista: (valor, texto).
    pub fn list_options(&self, property: &str) -> Vec<(String, String)> {
        let obs = self.obs;
        let name = cstr(property);
        // SAFETY: las propiedades viven hasta el final de la función y los índices
        // se limitan al número de elementos.
        unsafe {
            let Some(props) = Properties::from_raw(obs, (obs.obs_source_properties)(self.ptr)) else {
                return Vec::new();
            };
            let list = (obs.obs_properties_get)(props.ptr(), name.as_ptr());
            if list.is_null() || (obs.obs_property_get_type)(list) != sys::OBS_PROPERTY_LIST {
                return Vec::new();
            }
            let is_int = (obs.obs_property_list_format)(list) == sys::OBS_COMBO_FORMAT_INT;
            (0..(obs.obs_property_list_item_count)(list))
                .filter(|&i| !(obs.obs_property_list_item_disabled)(list, i))
                .map(|i| {
                    let value = if is_int {
                        (obs.obs_property_list_item_int)(list, i).to_string()
                    } else {
                        string((obs.obs_property_list_item_string)(list, i))
                    };
                    (value, string((obs.obs_property_list_item_name)(list, i)))
                })
                .collect()
        }
    }
}

impl Encoder {
    /// Comprime lo que compone `source`, que debe vivir más que el codificador.
    pub fn video(obs: &'static Obs, id: &str, settings: &Value, source: *mut sys::video_t) -> Option<Self> {
        let (id, data) = (cstr(id), Data::new(obs, settings));
        // SAFETY: cadenas y datos vivos durante la llamada.
        unsafe {
            let ptr = (obs.obs_video_encoder_create)(id.as_ptr(), c"video".as_ptr(), data.ptr(), std::ptr::null_mut());
            let encoder = Self::from_raw(obs, ptr)?;
            (obs.obs_encoder_set_video)(ptr, source);
            Some(encoder)
        }
    }

    pub fn aac(obs: &'static Obs, bitrate_kbps: u32) -> Option<Self> {
        let data = Data::new(obs, &serde_json::json!({ "bitrate": bitrate_kbps }));
        // SAFETY: cadenas y datos vivos durante la llamada.
        unsafe {
            let ptr = (obs.obs_audio_encoder_create)(
                c"ffmpeg_aac".as_ptr(),
                c"audio".as_ptr(),
                data.ptr(),
                0,
                std::ptr::null_mut(),
            );
            let encoder = Self::from_raw(obs, ptr)?;
            (obs.obs_encoder_set_audio)(ptr, (obs.obs_get_audio)());
            Some(encoder)
        }
    }

    pub fn last_error(&self) -> String {
        // SAFETY: puntero válido; la cadena se copia.
        unsafe { string((self.obs.obs_encoder_get_last_error)(self.ptr)) }
    }
}

impl Output {
    pub fn new(obs: &'static Obs, id: &str, settings: &Value) -> Option<Self> {
        let (id, data) = (cstr(id), Data::new(obs, settings));
        // SAFETY: cadenas y datos vivos durante la llamada.
        unsafe {
            Self::from_raw(obs, (obs.obs_output_create)(id.as_ptr(), id.as_ptr(), data.ptr(), std::ptr::null_mut()))
        }
    }

    pub fn last_error(&self) -> String {
        // SAFETY: puntero válido; la cadena se copia.
        unsafe { string((self.obs.obs_output_get_last_error)(self.ptr)) }
    }
}
