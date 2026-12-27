use crate::dialog::{MatchRegion, MatchTemplate};
use crate::digits::DigitReader;
use e7_core::forge::{Observation, Scene};
use e7_core::{AspectMode, FrameGeometry, LayoutAnchor};
use image::{
    RgbImage,
    imageops::{FilterType, crop_imm, resize},
};

type Rect = [u32; 4];
struct Probe {
    rect: Rect,
    threshold: f32,
    template: MatchTemplate,
}

impl Probe {
    fn locate(&self, frame: &RgbImage) -> Option<(i32, i32)> {
        let [left, top, width, height] = self.rect;
        let region = crop_imm(frame, left, top, width, height).to_image();
        let (score, dx, dy) = MatchRegion::new(&region).locate(&self.template);
        (score >= self.threshold).then_some((
            (left + dx + self.template.image.width() / 2) as i32,
            (top + dy + self.template.image.height() / 2) as i32,
        ))
    }
}

macro_rules! probe {
    ($name:literal, $rect:expr, $threshold:expr) => {
        Probe {
            rect: $rect,
            threshold: $threshold,
            template: MatchTemplate::new(
                image::load_from_memory(include_bytes!(concat!(
                    "../../../assets/artena_forge/",
                    $name,
                    ".png"
                )))
                .map_err(|error| error.to_string())?
                .into_rgb8(),
            ),
        }
    };
}

pub struct ForgeVision {
    scenes: Vec<(Scene, Probe)>,
    lock: Probe,
    silver: Probe,
    sell: Probe,
    digits: DigitReader,
}

fn hsv([red, green, blue]: [u8; 3]) -> [u8; 3] {
    let value = red.max(green).max(blue);
    let range = value - red.min(green).min(blue);
    if range == 0 {
        return [0, 0, value];
    }
    let diff = |first: u8, second: u8| (first as f32 - second as f32) * 30.0 / range as f32;
    let hue = if value == red {
        diff(green, blue)
    } else if value == green {
        60.0 + diff(blue, red)
    } else {
        120.0 + diff(red, green)
    };
    [
        (hue.round() as i32).rem_euclid(180) as u8,
        (255.0 * range as f32 / value as f32).round() as u8,
        value,
    ]
}

fn matches_color(
    frame: &RgbImage,
    [left, top, width, height]: Rect,
    low: [u8; 3],
    high: [u8; 3],
    count: usize,
    convert: bool,
) -> bool {
    let mut hits = 0;
    for row in top..top + height {
        for column in left..left + width {
            let pixel = frame.get_pixel(column, row).0;
            let values = if convert { hsv(pixel) } else { pixel };
            if (0..3).all(|channel| (low[channel]..=high[channel]).contains(&values[channel])) {
                hits += 1;
                if hits >= count {
                    return true;
                }
            }
        }
    }
    false
}

pub fn point(geometry: &FrameGeometry, (left, top): (i32, i32)) -> (i32, i32) {
    geometry.point(left as f32 / 1.5, top as f32 / 1.5, LayoutAnchor::Center)
}

impl ForgeVision {
    pub fn embedded() -> Result<Self, String> {
        use Scene::*;
        Ok(Self {
            scenes: vec![
                (
                    LevelUp,
                    probe!("shop_upgrade_popup", [697, 180, 126, 400], 0.87),
                ),
                (
                    LevelUp,
                    probe!("shop_upgrade_popup_compact", [697, 180, 126, 400], 0.87),
                ),
                (
                    Challenge,
                    probe!("challenge_confirm", [743, 905, 131, 71], 0.87),
                ),
                (Storage, probe!("storage_panel", [337, 96, 94, 82], 0.90)),
                (Upgrade, probe!("upgrade_panel", [877, 463, 167, 57], 0.90)),
                (
                    Loss,
                    probe!("challenge_failure", [865, 127, 221, 161], 0.88),
                ),
                (Win, probe!("challenge_success", [862, 129, 244, 148], 0.87)),
                (Battle, probe!("challenge_battle", [140, 931, 81, 85], 0.88)),
                (Main, probe!("main_anvil", [60, 642, 88, 77], 0.87)),
                (Lobby, probe!("lobby_anvil", [680, 915, 860, 115], 0.86)),
                (Lobby, probe!("lobby_anvil_cn", [680, 915, 860, 115], 0.86)),
            ],
            lock: probe!("card_lock", [114, 918, 42, 53], 0.87),
            silver: probe!("card_silver", [104, 910, 58, 54], 0.89),
            sell: probe!("storage_sell", [744, 886, 115, 79], 0.89),
            digits: DigitReader::embedded()?,
        })
    }

    pub fn observe(&self, image: &RgbImage) -> Result<(Observation, FrameGeometry), String> {
        let geometry =
            FrameGeometry::for_frame(image, AspectMode::Auto).ok_or("无法定位活动内容区")?;
        let (left, top) = point(&geometry, (0, 0));
        let (right, bottom) = point(&geometry, (1920, 1080));
        if left < 0
            || top < 0
            || right > image.width() as i32 + 1
            || bottom > image.height() as i32 + 1
            || right - left < 640
        {
            return Err("活动画面尺寸异常".into());
        }
        if (left, top, right, bottom) == (0, 0, 1920, 1080) && image.dimensions() == (1920, 1080) {
            return Ok((self.classify(image), geometry));
        }
        let region = crop_imm(
            image,
            left as u32,
            top as u32,
            right.min(image.width() as i32) as u32 - left as u32,
            bottom.min(image.height() as i32) as u32 - top as u32,
        );
        let frame = resize(&*region, 1920, 1080, FilterType::Triangle);
        Ok((self.classify(&frame), geometry))
    }

    fn classify(&self, frame: &RgbImage) -> Observation {
        let rgb = |rect, low, high, count| matches_color(frame, rect, low, high, count, false);
        let color = |rect, low, high, count| matches_color(frame, rect, low, high, count, true);
        let marks = |top| {
            [899, 935, 971, 1007]
                .into_iter()
                .all(|left| color([left, top, 14, 14], [38, 105, 106], [87, 255, 255], 22))
        };
        let mut result = Observation::default();
        for (scene, probe) in &self.scenes {
            let Some(location) = probe.locate(frame) else {
                continue;
            };
            match scene {
                Scene::Main => {
                    if !rgb([70, 658, 65, 46], [160, 142, 111], [255, 252, 230], 185) {
                        continue;
                    }
                    result.fever =
                        color([1486, 1020, 124, 38], [18, 140, 210], [36, 255, 255], 450)
                            && ![[240, 1065, 430, 15], [1370, 1065, 465, 15]]
                                .into_iter()
                                .any(|rect| rgb(rect, [155, 35, 0], [255, 184, 98], 255));
                    result.claim = rgb([1486, 95, 332, 5], [222, 171, 86], [255, 249, 190], 500);
                    result.challenge = marks(223);
                    result.upgrade_ready =
                        color([113, 582, 59, 106], [5, 110, 210], [22, 255, 255], 200);
                    result.full = rgb([1318, 856, 51, 42], [99, 0, 0], [210, 46, 42], 650);
                    result.bag = self
                        .digits
                        .read_fraction(&crop_imm(frame, 1268, 916, 190, 43).to_image());
                }
                Scene::Storage => {
                    result.sell_ready = self.sell.locate(frame).is_some()
                        && rgb([785, 921, 46, 24], [72, 53, 30], [133, 108, 78], 400);
                }
                Scene::Challenge if !marks(982) => continue,
                Scene::Lobby => result.entrance = Some(location),
                Scene::Upgrade => {
                    result.upgrade = (0..5).find(|&slot| {
                        color(
                            [160 + (f32::from(slot) * 337.5).round() as u32, 925, 125, 35],
                            [16, 90, 150],
                            [35, 255, 255],
                            120,
                        )
                    });
                    result.locked = self.lock.locate(frame).is_some()
                        && self.silver.locate(frame).is_none()
                        && rgb([126, 934, 14, 18], [232, 232, 230], [255, 255, 255], 95);
                }
                _ => {}
            }
            result.scene = *scene;
            break;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_embedded_event_pages_and_rejects_empty_frames() {
        let vision = ForgeVision::embedded().unwrap();
        let mut frame = RgbImage::new(1920, 1080);
        assert_eq!(vision.classify(&frame).scene, Scene::Unknown);
        for (scene, probe) in &vision.scenes {
            frame.fill(0);
            let [left, top, _, _] = probe.rect;
            image::imageops::replace(
                &mut frame,
                &probe.template.image,
                i64::from(left + 4),
                i64::from(top + 4),
            );
            if *scene == Scene::Challenge {
                for start in [899, 935, 971, 1007] {
                    for column in start..start + 14 {
                        for row in 982..996 {
                            frame.put_pixel(column, row, image::Rgb([0, 255, 0]));
                        }
                    }
                }
            }
            assert_eq!(vision.classify(&frame).scene, *scene, "{scene:?}");
        }
    }
}
