use crate::http_native::http_get_bytes;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

const WORKER_COUNT: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageKey {
    Support(i32),
    Chara(i32, i32),
    Skill(i32),
}

enum LoadedImage {
    Ok(ImageKey, ColorImage),
    Fail(ImageKey),
}

pub struct ImageCache {
    img_dir: PathBuf,
    textures: HashMap<ImageKey, TextureHandle>,
    failed: HashSet<ImageKey>,
    pending: HashSet<ImageKey>,
    req_tx: Sender<(ImageKey, PathBuf, Vec<String>)>,
    resp_rx: Receiver<LoadedImage>,
}

impl ImageCache {
    pub fn new(cache_dir: &Path, ctx: egui::Context) -> Self {
        let img_dir = cache_dir.join("img");
        let _ = fs::create_dir_all(&img_dir);

        let (req_tx, req_rx) = mpsc::channel::<(ImageKey, PathBuf, Vec<String>)>();
        let shared_rx = Arc::new(Mutex::new(req_rx));
        let (resp_tx, resp_rx) = mpsc::channel::<LoadedImage>();

        for _ in 0..WORKER_COUNT {
            let rx = Arc::clone(&shared_rx);
            let tx = resp_tx.clone();
            let ui_ctx = ctx.clone();
            thread::spawn(move || loop {
                let job = {
                    let guard = rx.lock().unwrap();
                    guard.recv()
                };
                let Ok((key, cache_file, urls)) = job else {
                    break;
                };
                let bytes = match fs::read(&cache_file) {
                    Ok(b) if !b.is_empty() => Some(b),
                    _ => {
                        let mut found = None;
                        for url in urls {
                            if let Ok((status, body)) = http_get_bytes(&url, &[], 10000) {
                                if (200..300).contains(&status) && !body.is_empty() {
                                    let tmp = cache_file.with_extension("png.tmp");
                                    if fs::write(&tmp, &body).is_ok() {
                                        let _ = fs::remove_file(&cache_file);
                                        let _ = fs::rename(&tmp, &cache_file);
                                    }
                                    found = Some(body);
                                    break;
                                }
                            }
                        }
                        found
                    }
                };

                let msg = match bytes.and_then(|b| decode_png_to_color_image(&b)) {
                    Some(ci) => LoadedImage::Ok(key, ci),
                    None => LoadedImage::Fail(key),
                };
                let _ = tx.send(msg);
                ui_ctx.request_repaint();
            });
        }

        Self {
            img_dir,
            textures: HashMap::new(),
            failed: HashSet::new(),
            pending: HashSet::new(),
            req_tx,
            resp_rx,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        let mut updated = false;
        while let Ok(msg) = self.resp_rx.try_recv() {
            match msg {
                LoadedImage::Ok(key, color_img) => {
                    self.pending.remove(&key);
                    let tex_name = format!("{:?}", key);
                    let handle = ctx.load_texture(tex_name, color_img, TextureOptions::LINEAR);
                    self.textures.insert(key, handle);
                    updated = true;
                }
                LoadedImage::Fail(key) => {
                    self.pending.remove(&key);
                    self.failed.insert(key);
                }
            }
        }
        updated
    }

    pub fn get(&mut self, key: ImageKey, _ctx: &egui::Context) -> Option<&TextureHandle> {
        if self.textures.contains_key(&key) {
            return self.textures.get(&key);
        }
        if self.failed.contains(&key) || self.pending.contains(&key) {
            return None;
        }

        let (cache_file, urls) = match &key {
            ImageKey::Support(sc_id) => {
                if *sc_id <= 0 {
                    self.failed.insert(key);
                    return None;
                }
                (
                    self.img_dir.join(format!("sup_{}.png", sc_id)),
                    vec![
                        format!("https://gametora.com/images/umamusume/supports/tex_support_card_{}.png", sc_id),
                        format!("https://gametora.com/images/umamusume/supports/support_card_s_{}.png", sc_id),
                    ],
                )
            }
            ImageKey::Chara(chara_id, card_id) => {
                if *chara_id <= 0 || *card_id <= 0 {
                    self.failed.insert(key);
                    return None;
                }
                (
                    self.img_dir.join(format!("chr_{}.png", card_id)),
                    vec![
                        format!("https://gametora.com/images/umamusume/characters/chara_stand_{}_{}.png", chara_id, card_id),
                        format!("https://gametora.com/images/umamusume/characters/thumb/chara_stand_{}_{}.png", chara_id, card_id),
                    ],
                )
            }
            ImageKey::Skill(icon_id) => {
                if *icon_id <= 0 {
                    self.failed.insert(key);
                    return None;
                }
                (
                    self.img_dir.join(format!("sk_{}.png", icon_id)),
                    vec![format!(
                        "https://gametora.com/images/umamusume/skill_icons/utx_ico_skill_{}.png",
                        icon_id
                    )],
                )
            }
        };

        self.pending.insert(key.clone());
        let _ = self.req_tx.send((key, cache_file, urls));
        None
    }
}

fn decode_png_to_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let pixels = rgba.as_flat_samples();
    Some(ColorImage::from_rgba_unmultiplied(size, pixels.as_slice()))
}
