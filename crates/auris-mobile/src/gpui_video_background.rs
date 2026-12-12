use super::{
    BackgroundImage, Context, Key, Path, PathBuf, PianoRoll, Result, fs, gpui_document_picker,
    picked_file, write_style,
};
use crate::gpui_roll::ui_language;

struct ImportedBackground {
    folder: tempfile::TempDir,
    path: PathBuf,
    image: BackgroundImage,
}

impl ImportedBackground {
    fn read(source: &Path, directory: &Path) -> Result<Self> {
        let name = source
            .file_name()
            .ok_or("The selected image has no filename")?;
        let image = BackgroundImage::load(source).map_err(|error| match error {
            auris_session::VideoError::Image { detail, .. } => {
                format!("{}: {detail}", name.to_string_lossy())
            }
            other => other.to_string(),
        })?;
        fs::create_dir_all(directory)?;
        let folder = tempfile::Builder::new()
            .prefix("image-")
            .tempdir_in(directory)?;
        let path = folder.path().join(name);
        fs::copy(source, &path)?;
        Ok(Self {
            folder,
            path,
            image,
        })
    }
}

impl PianoRoll {
    pub(super) fn choose_video_background(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.pick_video_background(cx) {
            self.video_dialog_error(error.to_string(), cx);
        }
    }

    fn pick_video_background(&mut self, cx: &mut Context<Self>) -> Result<()> {
        const FORMATS: &[&str] = &["png", "jpg", "jpeg", "webp"];
        let directory = self.project_library()?.video_background_directory();
        let staging = tempfile::tempdir()?;
        let reply = gpui_document_picker::pick_import(staging.path(), FORMATS, None)?;
        self.document_transfer = Some(Key::VideoChooseImage.get(ui_language()));
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result = match picked_file(&executor, reply).await {
                Ok(Some(source)) => {
                    executor
                        .spawn(async move {
                            ImportedBackground::read(&source, &directory)
                                .map(Some)
                                .map_err(|error| error.to_string())
                        })
                        .await
                }
                Ok(None) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = view.update(cx, |view, cx| {
                let result = match result {
                    Ok(image) if view.video_export.dialog.is_some() => {
                        if let Some(image) = image {
                            view.change_video_background(Some(image))
                                .map_err(|error| error.to_string())
                        } else {
                            Ok(())
                        }
                    }
                    Ok(_) => Ok(()),
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    view.video_dialog_error(error, cx);
                }
                view.finish_media_transfer(Ok(None), cx);
            });
            drop(staging);
        })
        .detach();
        cx.notify();
        Ok(())
    }

    pub(super) fn clear_video_background(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.change_video_background(None) {
            self.video_dialog_error(error.to_string(), cx);
        }
        cx.notify();
    }

    fn change_video_background(&mut self, image: Option<ImportedBackground>) -> Result<()> {
        let library = self.project_library()?;
        let mut style = self.video_export.style.clone();
        let previous = std::mem::replace(
            &mut style.background_image,
            image.as_ref().map(|value| value.path.clone()),
        );
        write_style(library, &style)?;
        let directory = library.video_background_directory();
        self.video_export.style = style;
        self.video_export.background = image.map(
            |ImportedBackground {
                 folder,
                 path,
                 image,
             }| {
                let _ = folder.keep();
                (path, Ok(image))
            },
        );
        if let Some(dialog) = &mut self.video_export.dialog {
            dialog.error = None;
        }
        self.video_export.redraw();
        if let Some(previous) = previous {
            remove_managed_image(&directory, &previous);
        }
        Ok(())
    }
}

fn remove_managed_image(directory: &Path, path: &Path) {
    let (Ok(directory), Ok(path)) = (directory.canonicalize(), path.canonicalize()) else {
        return;
    };
    let Some(parent) = path.parent() else { return };
    if parent.parent() == Some(directory.as_path())
        && parent
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("image-"))
        && fs::remove_file(&path).is_ok()
    {
        let _ = fs::remove_dir(parent);
    }
}
