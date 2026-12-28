//! Screens of the interface on things in the world: each is painted into a picture of its own whenever it looks different.
use crate::flat::Loaded;
use crate::library::Library;
use crate::overlay::{load_images, UiImages, UiOverlay};
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_ui::{AeroFont, DrawList};

pub(crate) struct PanelPicture {
    entity: u32,
    version: u32,
    image: Image,
    images: UiImages,
    list: DrawList,
    /// Its list isn't in the picture yet.
    is_new: bool,
}

impl PanelPicture {
    pub fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.image);
        self.images.values().for_each(|i| gpu.destroy_image(&i.0));
    }
}

/// What a panel should look like: its entity, a number that changes with it, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelWish {
    pub entity: u32,
    pub version: u32,
    pub size: [u32; 2],
}

impl UiOverlay {
    /// Calls `paint` for each panel that looks different from its picture. It says which images it needs. Panels that aren't
    /// among the wishes are gone.
    pub fn sync_panels(
        &mut self,
        gpu: &mut Gpu,
        library: &Library,
        wishes: &[PanelWish],
        mut paint: impl FnMut(usize, &AeroFont, &mut DrawList) -> Vec<String>,
    ) -> Result<()> {
        let mut old = std::mem::take(&mut self.panels);
        let mut done = Ok(());
        for (i, wish) in wishes.iter().enumerate() {
            let known = old.iter().position(|p| p.entity == wish.entity && p.image.size() == wish.size).map(|at| old.swap_remove(at));
            let is_same = known.as_ref().is_some_and(|p| p.version == wish.version);
            let mut now = match known {
                Some(known) => known,
                None => {
                    let desc = ImageDesc { width: wish.size[0], height: wish.size[1], format: Format::Rgba8, target: true, ..Default::default() };
                    match gpu.image(&desc) {
                        Ok(image) => PanelPicture { entity: wish.entity, version: 0, image, images: UiImages::new(), list: DrawList::default(), is_new: true },
                        Err(why) => {
                            done = Err(why);
                            continue;
                        }
                    }
                }
            };
            if !is_same {
                let names = paint(i, &self.font, &mut now.list);
                load_images(&mut now.images, gpu, library, &names);
                (now.version, now.is_new) = (wish.version, true);
            }
            self.panels.push(now);
        }
        old.into_iter().for_each(|p| p.destroy(gpu));
        done
    }

    /// Before anything that shows them.
    pub(crate) fn draw_panels(&mut self, c: &mut Commands) -> Result<()> {
        if !self.panels.iter().any(|p| p.is_new) {
            return Ok(());
        }
        let mut all = std::mem::take(&mut self.panels);
        let done = c.zone("panels", |c| {
            c.barrier(Commands::RASTER | Commands::COPY, Commands::RASTER);
            for panel in all.iter_mut().filter(|p| p.is_new) {
                let size = panel.image.size();
                self.fill(size.map(|n| n as f32), &panel.list, &panel.images, None);
                self.atlas.sync(c)?;
                let items = c.data(&self.batch.items)?;
                self.draw2d.record(c, &panel.image, Some([0.0; 4]), None, items, self.batch.items.len() as u32);
                panel.is_new = false;
            }
            c.barrier(Commands::RASTER, Commands::RASTER);
            Ok(())
        });
        self.panels = all;
        done
    }

    pub(crate) fn panel(&self, entity: u32) -> Option<Loaded> {
        let known = self.panels.iter().find(|p| p.entity == entity && !p.is_new)?;
        Some(Loaded { texture: known.image.texture, size: known.image.size() })
    }
}
