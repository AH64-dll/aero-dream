//! The live command `shape`: what a model is before anybody sees it, and how to describe a new one.
use aero_render::Library;
use aero_script::{rows, Material, Model};
use aero_world::{Text, World};
use std::collections::BTreeSet;

pub(crate) const SHAPE_HELP: &str = "shape NAME|WORDS - size, triangles and materials of a model. 'help shape' tells how to make models from words
model shape=\"box 2 1 1 bevel 0.05 mat oak | minus cylinder 0.3 3 at 0 0.2 0\", or the same words in a file NAME.shape, which is read again when it is saved. Metres, degrees, around the middle.
starts: box W H D [bevel B segs N], sphere R [subdiv 0-4], cylinder R H [segs N], cone R H, capsule R H, torus R r, prism R H SIDES, wedge W H D, stairs W H D STEPS, arch W H D THICK, ladder W H [GAP], panel W H D CORNER, plate H X Z X Z X Z.. [round] [ring W] (any outline seen from above; ring keeps only a border outside it), pipe R X Y Z X Y Z.. [closed], sweep W H X Y Z.., lathe R Y R Y.. [open], ready NAME
then, in this order of working: at X Y Z, rot X Y Z, scale S or X Y Z, mirror x|y|z (turns it over), subdiv N, repeat line N DX DY DZ, repeat ring N RADIUS, repeat grid NX NY NZ DX DY DZ, part NAME, mat LOOK [rough 0-1] [metal 0-1] [glow N] [clear 0-1] [coat 0-1] [fuzz 0-1] [waxy 0-1]
pictures on it: mat look=NAME[/wear=0.4][/tint=#7fc4c9][/tint2=..][/size=2x1 metres][/turn][/moss=0.3], such as siding, painted_planks, old_planks, corrugated, wood_panel, stripes, checks, fur, floor_tiles, concrete, rust, linen, palm_bark. With holes to see through: net, chain_link, screen. A sign: mat look=words:BAIT_SHOP/ink=#fff/paper=#2f7f86/wear=0.3/border (_ is a space, + another line). Leaves with holes: mat leaves=fan, on a panel that grows upwards
plants: plant live_oak|oak|cypress|coconut|cabbage|palmetto|reeds|grass|fern|broad|bush|flowers|ivy|log [height M] [spread 0.5-2] [lean 0-1] [moss 0-1] [seed N]. They stand on their place and move in the sky's wind
next stages after '|': another shape, or join (stands in it, cheapest), union (melts into the same material), minus, intersect
people: humanoid [male|female|child|boy|girl] [slim|strong|heavy] [height M] [build 0-1] [age 0-1|18-90] [skin 0-1|LOOK] [face 0-7|oval|round|square|heart|long|strong|soft|aged] [hair short|long|tail|curly|bald|LOOK] [hair_color LOOK] [beard none|stubble|short|full|mustache] [shirt|trousers|skirt|longskirt|dress|gown|coat|longcoat|cape|hat|helmet|armour|belt|shoes|eyes LOOK|none] [seed N] (key=value or key value); animals: dog|puppy|cat|kitten|wolf|horse|pony|deer|cow [height M, at the shoulders] [build 0-1] [coat|mane|eyes LOOK] [seed N]";

pub(crate) const LOOKS_HELP: &str = "looks - every name for model.material, material.look and `mat` in shapes. Pictures take more words: model.material=\"oak planks=4 wear=0.3 | wet 0.25\"
words: scale planks rows cols wear chips rust rivets age rough metal strength tint seed; after | wet wear dirt moss snow rust rough metal tint. Pictures lie in real metres, material.repeat makes them finer. In shapes: mat look=old_planks/wear=0.3";

/// What `looks` answers.
pub(crate) fn looks() -> String {
    let plain: Vec<&str> = aero_shape::LOOKS.iter().map(|l| l.0).filter(|l| aero_paint::parse_recipe(l).is_err()).collect();
    let pictures: Vec<String> = aero_paint::MAT_NAMES.iter().map(|n| n.replace(' ', "_")).collect();
    format!("pictures: {}\nplain: {}, red and other colours, #rrggbb", pictures.join(" "), plain.join(" "))
}

/// Says once for each name that it is no look and nobody's name.
pub(crate) fn unknown_looks(world: &World, known: &mut BTreeSet<Text>) -> Vec<String> {
    let mut wrong = Vec::new();
    let named = rows::<Model>(world).1.iter().map(|m| (m.material, true));
    for (name, is_model) in named.chain(rows::<Material>(world).1.iter().map(|m| (m.look, false))) {
        let text = world.texts.get(name);
        if name.0 == 0 || (is_model && world.names().contains_key(text)) || !known.insert(name) || aero_render::is_look(text) {
            continue;
        }
        let pictures: Vec<String> = aero_paint::MAT_NAMES.iter().map(|n| n.replace(' ', "_")).collect();
        let near = aero_world::closest(text, pictures.iter().map(String::as_str).chain(aero_shape::LOOKS.iter().map(|l| l.0)));
        let near = near.map(|n| format!(", did you mean '{n}'")).unwrap_or_default();
        // Of a known name the rest is wrong.
        let first = text.split([' ', '/']).next().unwrap_or(text);
        let why = if first != text && aero_render::is_look(first) { aero_paint::parse_recipe(text).err().map(|e| e.to_string()) } else { None };
        wrong.push(why.unwrap_or_else(|| format!("no look and no entity '{text}'{near}. `looks` lists the looks")));
    }
    wrong
}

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
    // From the file itself, since nothing keeps it.
    let file = library.find(words).and_then(|path| std::fs::read(path).ok()).unwrap_or_default();
    let left_out: String = aero_assets::left_out(&file).iter().map(|l| format!("\nwithout {l}")).collect();
    Ok(model.describe() + &left_out + &newer.unwrap_or_default())
}
