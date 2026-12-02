mod cloud;
mod preview;

pub use preview::PreviewHttp;

use crate::service::Result;
use gpui_kit::{Image, ImageFormat, ImageSource, SharedUri};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    io::Write,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
use uuid::Uuid;

const LOCAL: &str = "local";
const FOLDER: &str = "folder";
const PIC: &str = "pic";

type Options = BTreeMap<String, String>;
type SaveImage = Pin<Box<dyn Future<Output = Result<String>> + Send>>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ImageStorageSettings {
    pub provider: String,
    pub options: BTreeMap<String, Options>,
    local_folders: Vec<PathBuf>,
}

impl std::fmt::Debug for ImageStorageSettings {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImageStorageSettings")
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

impl Default for ImageStorageSettings {
    fn default() -> Self {
        Self {
            provider: LOCAL.into(),
            options: BTreeMap::new(),
            local_folders: Vec::new(),
        }
    }
}

impl ImageStorageSettings {
    pub fn configure(&mut self, provider: &Provider, options: Options, data: &Path) -> Result<()> {
        (provider.validate)(&options, data)?;
        if provider.id == LOCAL
            && let Some(folder) = options.get(FOLDER)
            && let Ok(folder) = local_folder(folder)
        {
            if !self.local_folders.contains(&folder) {
                self.local_folders.push(folder);
            }
        }
        self.provider = provider.id.into();
        self.options.insert(self.provider.clone(), options);
        Ok(())
    }

    pub async fn save(&self, data: &Path, image: Image) -> Result<String> {
        if image.bytes.is_empty() {
            return Err("The clipboard image is empty.".into());
        }
        let provider = PROVIDERS
            .iter()
            .find(|provider| provider.id == self.provider)
            .ok_or_else(|| format!("Unknown image storage provider: {}", self.provider))?;
        let empty = Options::new();
        let options = self.options.get(provider.id).unwrap_or(&empty);
        let name = format!("{}.{}", Uuid::now_v7(), image.format.extension());
        (provider.save)(options, data, name, image)?.await
    }

    pub fn image_source(&self, data: &Path, uri: &SharedUri) -> ImageSource {
        let reference = uri.as_ref();
        let path = reference
            .strip_prefix("pic/")
            .filter(|name| is_image_name(name))
            .map(|name| (data.join(PIC), name.to_owned()))
            .or_else(|| {
                let path = Url::parse(reference).ok()?.to_file_path().ok()?;
                let folder = path.parent()?;
                let name = path.file_name()?.to_str()?;
                (is_image_name(name)
                    && (self.local_folders.iter().any(|stored| stored == folder)
                        || self
                            .options
                            .get(LOCAL)
                            .and_then(|options| options.get(FOLDER))
                            .and_then(|stored| local_folder(stored).ok())
                            .is_some_and(|stored| stored == folder)))
                .then(|| (folder.to_owned(), name.to_owned()))
            });
        if let Some((folder, name)) = path {
            let file = folder.join(name);
            // Render only managed files, including when a synced note supplies the URL.
            if std::fs::symlink_metadata(&file).is_ok_and(|metadata| metadata.is_file()) {
                return file.into();
            }
            return ImageSource::from("");
        }
        if reference.starts_with("data:")
            && let Ok(data) = data_url::DataUrl::process(reference)
            && let Some(format) = ImageFormat::from_mime_type(&format!(
                "{}/{}",
                data.mime_type().type_,
                data.mime_type().subtype
            ))
            && let Ok((bytes, _)) = data.decode_to_vec()
        {
            return Arc::new(Image::from_bytes(format, bytes)).into();
        }
        uri.clone().into()
    }
}

fn is_image_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(id, extension)| {
        id.len() == 36
            && Uuid::parse_str(id).is_ok()
            && matches!(
                extension,
                "png" | "jpg" | "webp" | "gif" | "svg" | "bmp" | "tiff" | "ico" | "pnm"
            )
    })
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub secret: bool,
}

impl Field {
    const fn text(key: &'static str, label: &'static str, placeholder: &'static str) -> Self {
        Self {
            key,
            label,
            placeholder,
            secret: false,
        }
    }

    const fn secret(key: &'static str, label: &'static str) -> Self {
        Self {
            secret: true,
            ..Self::text(key, label, "")
        }
    }
}

pub trait ImageStorage: Sized + Send + 'static {
    const ID: &'static str;
    const LABEL: &'static str;
    const FIELDS: &'static [Field];

    fn help(_: &Path) -> Option<String> {
        None
    }

    fn configure(options: &Options, data: &Path) -> Result<Self>;
    fn save(self, name: String, image: Image) -> impl Future<Output = Result<String>> + Send;
}

pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    pub fields: &'static [Field],
    pub help: fn(&Path) -> Option<String>,
    validate: fn(&Options, &Path) -> Result<()>,
    save: fn(&Options, &Path, String, Image) -> Result<SaveImage>,
}

impl Provider {
    const fn new<S: ImageStorage>() -> Self {
        Self {
            id: S::ID,
            label: S::LABEL,
            fields: S::FIELDS,
            help: S::help,
            validate: |options, data| S::configure(options, data).map(drop),
            save: |options, data, name, image| {
                let storage = S::configure(options, data)?;
                Ok(Box::pin(storage.save(name, image)))
            },
        }
    }
}

pub static PROVIDERS: &[Provider] = &[
    Provider::new::<Local>(),
    Provider::new::<cloud::R2>(),
    Provider::new::<cloud::Oss>(),
];

struct Local {
    folder: PathBuf,
    use_default: bool,
}

impl ImageStorage for Local {
    const ID: &'static str = LOCAL;
    const LABEL: &'static str = "Local folder";
    const FIELDS: &'static [Field] = &[Field::text(FOLDER, "Folder path", "")];

    fn help(data: &Path) -> Option<String> {
        Some(format!("Leave blank to use {}.", data.join(PIC).display()))
    }

    fn configure(options: &Options, data: &Path) -> Result<Self> {
        match options.get(FOLDER).filter(|path| !path.is_empty()) {
            Some(path) => Ok(Self {
                folder: local_folder(path)?,
                use_default: false,
            }),
            None => Ok(Self {
                folder: data.join(PIC),
                use_default: true,
            }),
        }
    }

    async fn save(self, name: String, image: Image) -> Result<String> {
        tokio::task::spawn_blocking(move || {
            let Self {
                folder,
                use_default,
            } = self;
            let path = folder.join(&name);
            let reference = if use_default {
                format!("{PIC}/{name}")
            } else {
                Url::from_file_path(&path)
                    .map_err(|_| "Couldn’t create a URL for the image path.")?
                    .into()
            };
            let write = || -> std::io::Result<()> {
                std::fs::create_dir_all(&folder)?;
                let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                file.write_all(&image.bytes)?;
                file.persist_noclobber(&path)?;
                Ok(())
            };
            write().map_err(|error| format!("Couldn’t save {}. {error}", path.display()))?;
            Ok(reference)
        })
        .await
        .map_err(|error| error.to_string())?
    }
}

fn local_folder(path: &str) -> Result<PathBuf> {
    let path = Path::new(path);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(
            "Enter an absolute image folder path without parent-directory segments.".into(),
        );
    }
    Url::from_directory_path(path)
        .and_then(|url| url.to_file_path())
        .map_err(|_| "The image folder path can’t be represented as a file URL.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use gpui_kit::Resource;

    #[tokio::test]
    async fn existing_profiles_save_images_next_to_the_database() {
        let profile = tempfile::tempdir().unwrap();
        let settings: Settings = serde_json::from_str(r#"{"appearance":"dark"}"#).unwrap();
        let image = Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]);
        let reference = settings
            .image_storage
            .save(profile.path(), image.clone())
            .await
            .unwrap();
        assert!(reference.starts_with("pic/"));
        let path = profile.path().join(&reference);
        assert_eq!(std::fs::read(&path).unwrap(), image.bytes);
        let source = settings
            .image_storage
            .image_source(profile.path(), &reference.into());
        assert!(matches!(source, ImageSource::Resource(Resource::Path(actual)) if *actual == path));
    }

    #[tokio::test]
    async fn custom_image_urls_keep_working_after_changing_folders() {
        let profile = tempfile::tempdir().unwrap();
        let initial = profile.path().join("Screenshots (旧)");
        let later = profile.path().join("Other");
        let mut settings = Settings::default();
        for (folder, screenshot) in [(&initial, true), (&later, false)] {
            settings
                .image_storage
                .configure(
                    &PROVIDERS[0],
                    Options::from([(FOLDER.into(), folder.to_str().unwrap().into())]),
                    profile.path(),
                )
                .unwrap();
            if screenshot {
                let image = Image::from_bytes(ImageFormat::Jpeg, vec![4, 5, 6]);
                let reference = settings
                    .image_storage
                    .save(profile.path(), image)
                    .await
                    .unwrap();
                let file = Url::parse(&reference).unwrap().to_file_path().unwrap();
                assert_eq!(file.parent().unwrap(), initial);
                assert_eq!(std::fs::read(&file).unwrap(), [4, 5, 6]);
            }
        }
        let path = profile.path().join("settings.json");
        settings.save(&path).unwrap();
        let settings = Settings::load(&path);
        let image = std::fs::read_dir(&initial)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let reference = Url::from_file_path(&image).unwrap().to_string();
        let source = settings
            .image_storage
            .image_source(profile.path(), &reference.into());
        assert!(
            matches!(source, ImageSource::Resource(Resource::Path(actual)) if *actual == image)
        );
        let unrelated = profile.path().join(image.file_name().unwrap());
        let reference = Url::from_file_path(unrelated).unwrap().to_string();
        assert!(matches!(
            settings
                .image_storage
                .image_source(profile.path(), &reference.into()),
            ImageSource::Resource(Resource::Uri(_))
        ));
    }
}
