//! The live command `shape`: what a model is before anybody sees it, and how to describe a new one.
use aero_render::Library;

pub(crate) const SHAPE_HELP: &str = "shape NAME|WORDS - size, triangles and materials of a model. 'help shape' tells how to make models from words
model shape=\"box 2 1 1 bevel 0.05 mat oak | minus cylinder 0.3 3 at 0 0.2 0\", or the same words in a file NAME.shape, which is read again when it is saved. Metres, degrees, around the middle.
starts: box W H D [bevel B segs N], sphere R [subdiv 0-4], cylinder R H [segs N], cone R H, capsule R H, torus R r, prism R H SIDES, wedge W H D, stairs W H D STEPS, arch W H D THICK, ladder W H [GAP], panel W H D CORNER, pipe R X Y Z X Y Z.. [closed], sweep W H X Y Z.., lathe R Y R Y.. [open], ready NAME
then, in this order of working: at X Y Z, rot X Y Z, scale S or X Y Z, mirror x|y|z (turns it over), subdiv N, repeat line N DX DY DZ, repeat ring N RADIUS, repeat grid NX NY NZ DX DY DZ, part NAME, mat LOOK [rough 0-1] [metal 0-1] [glow N] [clear 0-1] [coat 0-1] [fuzz 0-1] [waxy 0-1]
next stages after '|': join (stands in it, cheapest), union (melts into the same material), minus, intersect
people: humanoid [male|female|child|boy|girl] [slim|strong|heavy] [height M] [build 0-1] [age 0-1|18-90] [skin 0-1|LOOK] [face 0-7|oval|round|square|heart|long|strong|soft|aged] [hair short|long|tail|curly|bald|LOOK] [hair_color LOOK] [beard none|stubble|short|full|mustache] [shirt|trousers|skirt|longskirt|dress|gown|coat|longcoat|cape|hat|helmet|armour|belt|shoes|eyes LOOK|none] [seed N] (key=value or key value); animals: quadruped dog|horse [height M] [build 0-1] [coat|mane|eyes LOOK] [seed N]";

/// What `shape` answers.
pub(crate) fn shape(library: &Library, words: &str) -> Result<String, String> {
    if words.is_empty() {
        let looks: Vec<&str> = aero_shape::LOOKS.iter().map(|(name, _)| *name).collect();
        let ready: Vec<&str> = aero_shape::names().collect();
        return Ok(format!(
            "built in: {}\nready-made: {}\nmaterials for mat: {}, #rrggbb or r,g,b",
            aero_render::BUILT_IN.join(" "), ready.join(" "), looks.join(" ")
        ));
    }
    let model = library.get(words, true)?.ok_or("not loaded")?;
    let newer = library.trouble(words).map(|why| format!("\nBUT this is the version before. Now: {why}"));
    Ok(model.describe() + &newer.unwrap_or_default())
}
