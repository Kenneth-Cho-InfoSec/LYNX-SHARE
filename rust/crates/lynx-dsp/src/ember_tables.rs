//! Tables of Ember's measured characters (`EmberCharacters.inc`) and Saturn style laws
//! (`EmberSaturnStyles.inc`), generated from the C++ initialisers.

#[derive(Clone, Copy)]
pub struct CharacterData {
    pub name: &'static str,
    pub family: i32,
    pub p: f32,
    pub bias: f32,
    pub drive_db: [f32; 6],
    pub gain_db: [f32; 6],
    pub high_passes: i32,
    pub low_passes: i32,
    pub hp_hz: f32,
    pub hp_q: f32,
    pub lp_hz: f32,
    pub lp_q: f32,
    pub bell_hz: [f32; 3],
    pub bell_db: [f32; 3],
    pub bell_q: [f32; 3],
    pub eq_db: f32,
}

#[derive(Clone, Copy)]
pub struct SaturnFilter {
    pub type_: i32,
    pub hz: f32,
    pub db: f32,
    pub q: f32,
    pub slope: i32,
}

impl SaturnFilter {
    pub const NONE: Self = Self { type_: 0, hz: 0.0, db: 0.0, q: 0.0, slope: 0 };
}

#[derive(Clone, Copy)]
pub struct SaturnStyle {
    pub curve: i32,
    pub power: f32,
    pub neg_scale: f32,
    pub drive_lo_db: f32,
    pub drive_hi_db: f32,
    pub ref_db: f32,
    pub trim_db: f32,
    pub dynamic_knee: i32,
    pub amp: i32,
    pub pres: i32,
    pub posts: i32,
    pub pre: [SaturnFilter; 4],
    pub post: [SaturnFilter; 4],
}

pub const CHARACTERS: usize = 28;

pub const CHARACTER_TABLE: [CharacterData; CHARACTERS] = [
    CharacterData {
        name: "Glass valve", family: 0, p: 2.0, bias: 0.05,
        drive_db: [-41.5, -33.5, -15.5, -4.0, 3.0, 8.5], gain_db: [0.263694, 0.265901, 0.289376, 0.512896, 1.19923, 2.61361],
        high_passes: 0, low_passes: 0, hp_hz: 20.0, hp_q: 1.08922, lp_hz: 2254.46, lp_q: 0.64383,
        bell_hz: [234.181, 2208.57, 4639.91], bell_db: [-0.118735, -0.187132, 0.0105355], bell_q: [0.341436, 0.212825, 0.882534], eq_db: 0.204095,
    },
    CharacterData {
        name: "Bright valve", family: 0, p: 1.5, bias: 0.05,
        drive_db: [-3.0, -0.5, 3.0, 5.5, 10.5, 14.5], gain_db: [1.09974, 1.43546, 2.094, 2.918, 4.78244, 7.12961],
        high_passes: 2, low_passes: 1, hp_hz: 23.6557, hp_q: 0.674301, lp_hz: 20000.0, lp_q: 0.832228,
        bell_hz: [225.272, 2562.2, 3799.91], bell_db: [-0.759036, -1.38774, 0.65536], bell_q: [0.297993, 0.271389, 0.230117], eq_db: 0.930599,
    },
    CharacterData {
        name: "Round valve", family: 0, p: 2.0, bias: 0.2,
        drive_db: [-2.5, 1.0, 4.0, 9.5, 15.5, 21.0], gain_db: [1.70843, 1.83272, 1.66171, 2.45699, 5.48561, 10.2362],
        high_passes: 2, low_passes: 2, hp_hz: 30.3379, hp_q: 0.813323, lp_hz: 18242.9, lp_q: 0.827195,
        bell_hz: [320.562, 1200.43, 2163.19], bell_db: [-1.01883, 1.49937, -1.39845], bell_q: [0.426937, 1.2584, 0.295223], eq_db: 0.290802,
    },
    CharacterData {
        name: "Cracked valve", family: 0, p: 2.0, bias: 0.2,
        drive_db: [-3.5, 8.0, 21.5, 34.0, 46.5, 56.0], gain_db: [-0.0243211, -0.0899504, -0.194671, 5.44, 16.1479, 25.5399],
        high_passes: 1, low_passes: 4, hp_hz: 20.0, hp_q: 0.389999, lp_hz: 18158.5, lp_q: 0.822963,
        bell_hz: [232.59, 513.67, 12485.5], bell_db: [-13.5357, -2.19458, -1.59334], bell_q: [9.31302, 3.45963, 2.20484], eq_db: 0.104696,
    },
    CharacterData {
        name: "Light reel", family: 0, p: 2.5, bias: 0.0,
        drive_db: [-22.5, -22.0, -20.5, -13.5, -3.5, 5.0], gain_db: [0.104593, 0.104672, 0.104843, 0.1099, 0.213693, 0.720355],
        high_passes: 0, low_passes: 0, hp_hz: 84.3005, hp_q: 0.651948, lp_hz: 3264.96, lp_q: 0.881046,
        bell_hz: [159.584, 783.714, 6858.95], bell_db: [5.0633e-05, 1.55982e-05, 2.89628e-05], bell_q: [0.386636, 0.908358, 0.201868], eq_db: -2.9932e-05,
    },
    CharacterData {
        name: "Open reel", family: 0, p: 2.5, bias: 0.0,
        drive_db: [0.0, 4.0, 9.5, 15.0, 21.5, 27.5], gain_db: [1.02397, 1.16241, 1.34578, 1.83709, 4.98405, 10.8802],
        high_passes: 0, low_passes: 0, hp_hz: 20.0, hp_q: 0.396901, lp_hz: 4471.64, lp_q: 1.11081,
        bell_hz: [178.143, 917.155, 456.841], bell_db: [-0.00175055, -0.000566113, 0.000424106], bell_q: [2.12223, 2.38822, 0.203235], eq_db: 0.000103346,
    },
    CharacterData {
        name: "Thick reel", family: 0, p: 2.5, bias: 0.0,
        drive_db: [1.0, 4.0, 9.5, 15.0, 21.0, 28.0], gain_db: [1.91634, 1.95298, 2.06402, 2.38642, 4.9711, 11.3909],
        high_passes: 2, low_passes: 3, hp_hz: 32.0415, hp_q: 0.835638, lp_hz: 19062.9, lp_q: 0.732305,
        bell_hz: [414.936, 1169.33, 2381.63], bell_db: [-0.939369, 1.17042, -1.20599], bell_q: [0.338495, 0.974191, 0.269698], eq_db: 0.508608,
    },
    CharacterData {
        name: "Worn reel", family: 0, p: 1.5, bias: 0.0,
        drive_db: [-1.0, 5.5, 15.0, 23.5, 32.5, 41.5], gain_db: [0.315678, 0.539907, 1.44453, 3.2932, 10.0945, 18.9143],
        high_passes: 2, low_passes: 2, hp_hz: 20.0, hp_q: 0.504771, lp_hz: 16549.9, lp_q: 0.823991,
        bell_hz: [152.807, 2029.17, 12181.3], bell_db: [-7.87349, -8.81986, -13.4525], bell_q: [0.242165, 0.280529, 0.762683], eq_db: 9.82538,
    },
    CharacterData {
        name: "Combo 59", family: 0, p: 1.5, bias: 0.35,
        drive_db: [10.0, 18.5, 28.0, 37.0, 46.5, 54.0], gain_db: [-1.59648, -2.09898, -0.115427, 7.27548, 15.1499, 22.6079],
        high_passes: 1, low_passes: 4, hp_hz: 73.5173, hp_q: 1.18489, lp_hz: 5418.42, lp_q: 0.789291,
        bell_hz: [347.981, 991.168, 2940.4], bell_db: [-5.41663, -3.83251, 7.36803], bell_q: [0.894279, 0.770889, 0.738211], eq_db: 2.88315,
    },
    CharacterData {
        name: "Stack 68", family: 0, p: 1.5, bias: 0.35,
        drive_db: [16.0, 24.5, 32.0, 40.0, 48.5, 54.5], gain_db: [-0.368586, -0.186512, 2.53325, 9.53048, 16.654, 22.5862],
        high_passes: 2, low_passes: 4, hp_hz: 99.5887, hp_q: 0.736165, lp_hz: 3557.52, lp_q: 0.905471,
        bell_hz: [75.3276, 537.51, 4867.87], bell_db: [3.6908, -0.56852, 23.2117], bell_q: [0.771058, 0.341553, 2.16659], eq_db: -1.07729,
    },
    CharacterData {
        name: "Stack crunch", family: 0, p: 2.5, bias: 0.05,
        drive_db: [17.5, 26.0, 35.0, 43.0, 51.5, 58.5], gain_db: [1.06942, 2.01465, 7.6855, 15.7354, 24.1513, 31.0253],
        high_passes: 2, low_passes: 4, hp_hz: 65.3962, hp_q: 0.884315, lp_hz: 5644.89, lp_q: 0.659088,
        bell_hz: [96.1639, 1569.07, 3833.44], bell_db: [-2.28809, -0.48436, 19.8428], bell_q: [0.635074, 1.61229, 2.06332], eq_db: -0.346994,
    },
    CharacterData {
        name: "Chime combo", family: 0, p: 2.0, bias: 0.5,
        drive_db: [21.5, 30.5, 41.0, 52.5, 57.0, 60.0], gain_db: [0.835021, 0.505769, 6.44851, 16.9273, 20.4644, 23.6592],
        high_passes: 2, low_passes: 4, hp_hz: 127.764, hp_q: 0.641611, lp_hz: 4200.49, lp_q: 0.655708,
        bell_hz: [74.4591, 751.34, 5939.91], bell_db: [8.76867, -8.87205, 17.9029], bell_q: [1.48167, 0.284057, 1.54821], eq_db: 8.62026,
    },
    CharacterData {
        name: "Velvet amp", family: 0, p: 6.0, bias: 0.5,
        drive_db: [-11.5, -3.5, 3.0, 8.5, 14.0, 20.0], gain_db: [-10.2343, -10.1649, -9.89127, -8.92236, -6.97385, -3.79105],
        high_passes: 2, low_passes: 4, hp_hz: 89.4598, hp_q: 1.29654, lp_hz: 6925.62, lp_q: 0.917881,
        bell_hz: [188.309, 874.683, 1812.19], bell_db: [-7.96425, -7.98898, 3.37401], bell_q: [0.23265, 0.540881, 0.474827], eq_db: 8.29384,
    },
    CharacterData {
        name: "Edge amp", family: 0, p: 2.5, bias: 0.2,
        drive_db: [17.5, 24.5, 30.5, 37.0, 43.0, 48.5], gain_db: [-8.21421, -7.12228, -5.31307, -1.53582, 3.14837, 8.04572],
        high_passes: 2, low_passes: 4, hp_hz: 107.788, hp_q: 0.70686, lp_hz: 7125.31, lp_q: 1.2265,
        bell_hz: [205.461, 1040.19, 3254.19], bell_db: [-7.59632, -6.0349, 2.71867], bell_q: [0.826244, 1.29253, 1.67033], eq_db: 5.95763,
    },
    CharacterData {
        name: "Solo amp", family: 0, p: 10.0, bias: 0.8,
        drive_db: [13.0, 27.0, 37.5, 49.0, 60.0, 60.0], gain_db: [-9.97477, -7.29646, -1.37539, 8.69318, 19.3017, 19.4083],
        high_passes: 1, low_passes: 3, hp_hz: 102.874, hp_q: 2.12622, lp_hz: 3562.94, lp_q: 0.478239,
        bell_hz: [156.906, 1141.53, 6449.03], bell_db: [-4.70803, -6.74536, 23.9888], bell_q: [1.41885, 1.47145, 0.685725], eq_db: 5.58768,
    },
    CharacterData {
        name: "Scream stack", family: 0, p: 1.5, bias: 0.2,
        drive_db: [2.5, 22.5, 45.0, 57.5, 60.0, 60.0], gain_db: [-3.68923, -3.17112, 14.0287, 26.6432, 29.1522, 29.153],
        high_passes: 1, low_passes: 3, hp_hz: 36.7876, hp_q: 0.777257, lp_hz: 6454.27, lp_q: 1.22904,
        bell_hz: [388.056, 1564.28, 3556.97], bell_db: [21.5621, 12.9944, -24.0], bell_q: [0.575012, 0.665017, 3.38285], eq_db: -17.9961,
    },
    CharacterData {
        name: "Output stage", family: 0, p: 2.0, bias: 0.1,
        drive_db: [3.0, 17.5, 36.0, 52.0, 60.0, 60.0], gain_db: [4.50212, 6.18034, 18.7295, 34.4352, 42.4565, 42.4881],
        high_passes: 1, low_passes: 3, hp_hz: 61.6424, hp_q: 0.307336, lp_hz: 2771.17, lp_q: 1.14792,
        bell_hz: [343.744, 384.32, 2109.75], bell_db: [-6.71328, 4.46635, -20.7891], bell_q: [1.75142, 1.98918, 1.24401], eq_db: 3.74055,
    },
    CharacterData {
        name: "Soft clip", family: 0, p: 1.0, bias: 0.0,
        drive_db: [-50.0, -43.5, -34.5, -25.0, -15.0, -3.5], gain_db: [0.0111499, 0.0199331, 0.0494163, 0.138251, 0.407925, 1.25435],
        high_passes: 0, low_passes: 0, hp_hz: 20.0, hp_q: 0.40178, lp_hz: 273.281, lp_q: 1.88944,
        bell_hz: [218.587, 1192.01, 1198.71], bell_db: [6.46239e-05, -2.03437e-05, 6.21485e-06], bell_q: [6.52761, 4.77736, 1.97287], eq_db: 1.27916e-06,
    },
    CharacterData {
        name: "Mellow clip", family: 0, p: 2.5, bias: 0.0,
        drive_db: [0.0, 2.0, 8.0, 14.5, 20.5, 26.5], gain_db: [1.03868, 0.967156, 1.06745, 1.67377, 4.30431, 10.1275],
        high_passes: 0, low_passes: 0, hp_hz: 20.0, hp_q: 1.79163, lp_hz: 2725.86, lp_q: 2.88919,
        bell_hz: [252.207, 422.82, 5622.87], bell_db: [-0.00190935, -0.00066498, -0.00110638], bell_q: [2.55153, 2.71368, 0.20386], eq_db: 0.000514225,
    },
    CharacterData {
        name: "Hard clip", family: 0, p: 1.0, bias: 0.0,
        drive_db: [-0.5, 13.0, 27.5, 42.5, 57.0, 60.0], gain_db: [4.20421, 4.95579, 8.0518, 16.7898, 29.4929, 32.486],
        high_passes: 0, low_passes: 0, hp_hz: 62.0236, hp_q: 0.388608, lp_hz: 2442.5, lp_q: 0.772697,
        bell_hz: [245.399, 1246.09, 6789.08], bell_db: [-0.00220631, -0.000964769, -0.00133148], bell_q: [0.775471, 1.50596, 0.20001], eq_db: 0.00133343,
    },
    CharacterData {
        name: "Iron light", family: 0, p: 6.0, bias: 0.05,
        drive_db: [-8.5, -8.5, -8.5, -3.0, 1.5, 5.5], gain_db: [0.017458, 0.0267117, 0.0545745, 0.142854, 0.396223, 0.970246],
        high_passes: 1, low_passes: 0, hp_hz: 20.0, hp_q: 0.681904, lp_hz: 1514.43, lp_q: 0.755099,
        bell_hz: [217.932, 2363.75, 6381.76], bell_db: [-0.126703, -0.190694, 0.0178835], bell_q: [0.303618, 0.200484, 1.01163], eq_db: 0.210846,
    },
    CharacterData {
        name: "Iron medium", family: 0, p: 6.0, bias: 0.05,
        drive_db: [-8.5, -6.0, 1.0, 7.5, 14.0, 20.5], gain_db: [0.0365462, 0.0494415, 0.105314, 0.365728, 1.34365, 4.28491],
        high_passes: 2, low_passes: 1, hp_hz: 20.0, hp_q: 0.696279, lp_hz: 19309.3, lp_q: 0.841171,
        bell_hz: [343.476, 1341.43, 7676.98], bell_db: [-0.0670909, -0.17353, 0.125841], bell_q: [0.624681, 0.28955, 0.48976], eq_db: 0.179012,
    },
    CharacterData {
        name: "Iron heavy", family: 0, p: 6.0, bias: 0.05,
        drive_db: [-8.5, 1.0, 10.0, 18.5, 27.0, 36.5], gain_db: [-0.151965, -0.126647, 0.0961309, 1.03084, 5.36424, 14.2351],
        high_passes: 2, low_passes: 0, hp_hz: 33.3416, hp_q: 0.734819, lp_hz: 2740.41, lp_q: 1.19422,
        bell_hz: [337.143, 1337.03, 4457.56], bell_db: [-0.713615, -0.449566, -0.497946], bell_q: [0.394695, 0.503933, 0.349535], eq_db: 0.904176,
    },
    CharacterData {
        name: "Blur", family: 0, p: 2.5, bias: 0.0,
        drive_db: [-3.0, -3.5, -3.5, -8.5, -11.5, -13.5], gain_db: [0.934874, -4.94954, -8.33968, -12.0534, -17.0757, -22.4539],
        high_passes: 0, low_passes: 0, hp_hz: 70.5037, hp_q: 1.55444, lp_hz: 20.0, lp_q: 0.896414,
        bell_hz: [364.869, 416.397, 1965.78], bell_db: [8.04021e-07, -4.63005e-07, 1.78674e-07], bell_q: [1.46215, 0.442161, 2.24638], eq_db: 1.84156e-07,
    },
    CharacterData {
        name: "Collapse", family: 0, p: 2.5, bias: 0.0,
        drive_db: [0.0, 2.0, 8.0, 14.5, 20.5, 26.5], gain_db: [1.03868, 0.967156, 1.06745, 1.67377, 4.30431, 10.1275],
        high_passes: 2, low_passes: 1, hp_hz: 20.0, hp_q: 1.56904, lp_hz: 20000.0, lp_q: 0.549451,
        bell_hz: [20.0, 20.0, 20000.0], bell_db: [-11.2464, -0.13775, 3.41621], bell_q: [1.03267, 0.988194, 0.788372], eq_db: 3.75201e-05,
    },
    CharacterData {
        name: "Wavefold", family: 1, p: 1.0, bias: 0.0,
        drive_db: [3.5, 14.0, 24.5, 31.5, 37.0, 40.0], gain_db: [1.10249, 1.70097, 3.79832, 7.38587, 7.89498, 14.5928],
        high_passes: 0, low_passes: 0, hp_hz: 117.978, hp_q: 1.71829, lp_hz: 2096.69, lp_q: 1.15153,
        bell_hz: [356.005, 825.218, 1904.83], bell_db: [1.54022e-06, -5.64663e-07, 5.81918e-07], bell_q: [3.31129, 0.216415, 1.13732], eq_db: 3.7007e-07,
    },
    CharacterData {
        name: "Octave rectifier", family: 2, p: 1.0, bias: 0.0,
        drive_db: [-1.5, -1.5, -1.5, -1.5, -1.5, -1.5], gain_db: [3.76953, 3.76953, 3.76953, 3.76953, 3.76953, 3.76953],
        high_passes: 2, low_passes: 0, hp_hz: 33.3852, hp_q: 6.75997, lp_hz: 20.0, lp_q: 2.71417,
        bell_hz: [282.75, 263.705, 20000.0], bell_db: [20.1087, -2.23627, -5.10554], bell_q: [8.9275, 0.78973, 4.35717], eq_db: 0.186884,
    },
    CharacterData {
        name: "Wreck", family: 0, p: 1.0, bias: 0.2,
        drive_db: [-50.0, -50.0, 12.5, 28.0, 25.5, 26.0], gain_db: [0.366761, -3.01922, -14.8759, -19.24, -24.9551, -27.5726],
        high_passes: 0, low_passes: 0, hp_hz: 20.0, hp_q: 0.341122, lp_hz: 2381.47, lp_q: 0.679302,
        bell_hz: [197.558, 1211.3, 8390.07], bell_db: [0.00192243, 0.000370591, 0.000484496], bell_q: [3.09421, 0.671881, 0.200211], eq_db: -0.000464915,
    },
];

pub const SATURN_STYLES: [SaturnStyle; CHARACTERS] = [
    SaturnStyle {
        curve: 2, power: 1.0, neg_scale: 0.75, drive_lo_db: -48.0, drive_hi_db: 3.0, ref_db: -11.5, trim_db: 0.25,
        dynamic_knee: 0, amp: 0, pres: 2, posts: 2,
        pre: [SaturnFilter { type_: 2, hz: 100.0, db: -2.75, q: 0.3, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: 3.0, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 2, hz: 100.0, db: 3.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: -2.75, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 2, power: 0.8, neg_scale: 0.5, drive_lo_db: -24.0, drive_hi_db: 12.0, ref_db: -10.0, trim_db: -0.3,
        dynamic_knee: 0, amp: 0, pres: 1, posts: 2,
        pre: [SaturnFilter { type_: 5, hz: 8000.0, db: 1.5, q: 0.41585, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 3, hz: 24.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 2, hz: 100.0, db: 0.5, q: 0.41585, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 11, power: 1.0, neg_scale: 1.0, drive_lo_db: -20.0, drive_hi_db: 6.0, ref_db: -12.0, trim_db: -0.5,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 2,
        pre: [SaturnFilter { type_: 3, hz: 24.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 7, hz: 1200.0, db: 1.5, q: 1.8856, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: 3.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 0, hz: 18000.0, db: 0.0, q: 1.0, slope: 3 }], post: [SaturnFilter { type_: 2, hz: 100.0, db: 3.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 0, hz: 20000.0, db: 0.0, q: 1.0, slope: 3 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 11, power: 1.0, neg_scale: 1.0, drive_lo_db: -18.0, drive_hi_db: 48.0, ref_db: -30.0, trim_db: -1.0,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 1,
        pre: [SaturnFilter { type_: 7, hz: 24.0, db: 30.0, q: 9.4281, slope: 1 }, SaturnFilter { type_: 7, hz: 38.0, db: 10.0, q: 14.142, slope: 1 }, SaturnFilter { type_: 7, hz: 240.0, db: -15.0, q: 18.856, slope: 1 }, SaturnFilter { type_: 7, hz: 557.0, db: -17.0, q: 37.712, slope: 1 }], post: [SaturnFilter { type_: 3, hz: 60.0, db: 12.0, q: 1.0, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 6, power: 1.0, neg_scale: 1.0, drive_lo_db: -48.0, drive_hi_db: 3.0, ref_db: -10.0, trim_db: 0.1,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 6, power: 1.0, neg_scale: 1.0, drive_lo_db: -6.0, drive_hi_db: 24.0, ref_db: -18.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 8, power: 1.0, neg_scale: 1.0, drive_lo_db: -6.0, drive_hi_db: 24.0, ref_db: -18.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 3, posts: 2,
        pre: [SaturnFilter { type_: 7, hz: 1200.0, db: 1.0, q: 1.8856, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: 2.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 3, hz: 24.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter::NONE], post: [SaturnFilter { type_: 2, hz: 100.0, db: 3.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 0, hz: 18000.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 7, power: 1.0, neg_scale: 1.0, drive_lo_db: -6.0, drive_hi_db: 36.0, ref_db: -24.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 3, posts: 1,
        pre: [SaturnFilter { type_: 3, hz: 30.0, db: 0.0, q: 1.5, slope: 1 }, SaturnFilter { type_: 5, hz: 1000.0, db: -2.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 7, hz: 16000.0, db: 30.0, q: 2.8284, slope: 1 }, SaturnFilter::NONE], post: [SaturnFilter { type_: 0, hz: 7000.0, db: 0.0, q: 1.2, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 11, power: 1.0, neg_scale: 1.0, drive_lo_db: -6.0, drive_hi_db: 40.0, ref_db: -26.0, trim_db: 2.0,
        dynamic_knee: 0, amp: 1, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 53.502, db: 0.0, q: 1.4803, slope: 0 }, SaturnFilter { type_: 7, hz: 366.85, db: -3.0755, q: 1.3633, slope: 1 }, SaturnFilter { type_: 7, hz: 3378.4, db: 8.0, q: 0.81336, slope: 1 }, SaturnFilter { type_: 0, hz: 6067.6, db: 0.0, q: 0.8264, slope: 3 }], post: [SaturnFilter { type_: 3, hz: 30.0, db: 0.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 7, hz: 174.37, db: 6.8263, q: 0.23385, slope: 1 }, SaturnFilter { type_: 7, hz: 954.65, db: -7.4591, q: 0.57458, slope: 1 }, SaturnFilter { type_: 0, hz: 8345.7, db: 0.0, q: 1.5693, slope: 1 }],
    },
    SaturnStyle {
        curve: 11, power: 1.0, neg_scale: 1.0, drive_lo_db: 0.0, drive_hi_db: 40.0, ref_db: -28.0, trim_db: 1.0,
        dynamic_knee: 0, amp: 1, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 60.0, db: 0.0, q: 1.0, slope: 6 }, SaturnFilter { type_: 7, hz: 240.0, db: -15.0, q: 3.0, slope: 1 }, SaturnFilter { type_: 7, hz: 1500.0, db: 6.0, q: 3.0, slope: 1 }, SaturnFilter { type_: 0, hz: 5000.0, db: 0.0, q: 2.0, slope: 3 }], post: [SaturnFilter { type_: 3, hz: 60.0, db: 0.0, q: 1.0, slope: 3 }, SaturnFilter { type_: 7, hz: 240.0, db: 15.0, q: 3.0, slope: 1 }, SaturnFilter { type_: 7, hz: 1500.0, db: -6.0, q: 3.0, slope: 1 }, SaturnFilter { type_: 0, hz: 5000.0, db: 0.0, q: 1.0, slope: 3 }],
    },
    SaturnStyle {
        curve: 8, power: 0.7, neg_scale: 0.75, drive_lo_db: 16.0, drive_hi_db: 60.0, ref_db: -30.0, trim_db: -1.0,
        dynamic_knee: 0, amp: 1, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 38.672, db: 0.0, q: 1.0738, slope: 1 }, SaturnFilter { type_: 7, hz: 2500.0, db: -6.0, q: 2.0599, slope: 1 }, SaturnFilter { type_: 7, hz: 350.0, db: -6.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 0, hz: 4073.7, db: 0.0, q: 8.0857, slope: 1 }], post: [SaturnFilter { type_: 7, hz: 4.0, db: 6.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 7, hz: 5650.0, db: -14.0, q: 14.0, slope: 1 }, SaturnFilter { type_: 7, hz: 2500.0, db: 4.0, q: 2.0913, slope: 1 }, SaturnFilter { type_: 7, hz: 6650.0, db: 8.0, q: 4.0, slope: 1 }],
    },
    SaturnStyle {
        curve: 11, power: 0.8, neg_scale: 1.0, drive_lo_db: 0.0, drive_hi_db: 55.0, ref_db: -34.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 1, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 60.0, db: 0.0, q: 1.0, slope: 3 }, SaturnFilter { type_: 7, hz: 350.0, db: -6.0, q: 1.5, slope: 3 }, SaturnFilter { type_: 7, hz: 4000.0, db: -8.0, q: 1.3, slope: 3 }, SaturnFilter { type_: 0, hz: 6379.4, db: 0.0, q: 0.46798, slope: 6 }], post: [SaturnFilter { type_: 3, hz: 57.553, db: 0.0, q: 1.1977, slope: 6 }, SaturnFilter { type_: 7, hz: 350.0, db: 6.0, q: 1.5, slope: 3 }, SaturnFilter { type_: 7, hz: 4000.0, db: 8.0, q: 1.3, slope: 3 }, SaturnFilter { type_: 0, hz: 7500.0, db: 0.0, q: 0.8, slope: 6 }],
    },
    SaturnStyle {
        curve: 0, power: 1.0, neg_scale: 0.2, drive_lo_db: -12.0, drive_hi_db: 24.0, ref_db: -12.0, trim_db: 3.0,
        dynamic_knee: 0, amp: 0, pres: 3, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 122.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 7, hz: 6324.0, db: 10.3, q: 0.42144, slope: 1 }, SaturnFilter { type_: 0, hz: 7015.0, db: 0.0, q: 1.0, slope: 1 }, SaturnFilter::NONE], post: [SaturnFilter { type_: 7, hz: 110.0, db: 10.38, q: 4.0682, slope: 1 }, SaturnFilter { type_: 7, hz: 436.38, db: -9.25, q: 0.3743, slope: 1 }, SaturnFilter { type_: 5, hz: 2816.3, db: 7.44, q: 0.41585, slope: 1 }, SaturnFilter { type_: 0, hz: 6517.6, db: 0.0, q: 3.118, slope: 1 }],
    },
    SaturnStyle {
        curve: 0, power: 0.8, neg_scale: 0.75, drive_lo_db: 24.0, drive_hi_db: 60.0, ref_db: -40.0, trim_db: 17.0,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 3,
        pre: [SaturnFilter { type_: 3, hz: 186.0, db: 0.0, q: 0.295, slope: 1 }, SaturnFilter { type_: 7, hz: 1033.7, db: -5.41, q: 0.79479, slope: 1 }, SaturnFilter { type_: 0, hz: 8446.0, db: 0.0, q: 1.1131, slope: 1 }, SaturnFilter { type_: 0, hz: 8446.0, db: 0.0, q: 2.6872, slope: 1 }], post: [SaturnFilter { type_: 7, hz: 112.9, db: 14.28, q: 2.3108, slope: 1 }, SaturnFilter { type_: 2, hz: 2179.3, db: -13.53, q: 1.0029, slope: 1 }, SaturnFilter { type_: 0, hz: 6517.6, db: 0.0, q: 2.568, slope: 1 }, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 0, power: 0.8, neg_scale: 0.5, drive_lo_db: 15.0, drive_hi_db: 87.0, ref_db: -33.0, trim_db: 17.0,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 2, hz: 93.707, db: 30.0, q: 0.85455, slope: 1 }, SaturnFilter { type_: 3, hz: 421.93, db: 0.0, q: 1.248, slope: 1 }, SaturnFilter { type_: 7, hz: 1289.9, db: -6.32, q: 1.7895, slope: 1 }, SaturnFilter { type_: 0, hz: 2100.0, db: 0.0, q: 1.0, slope: 1 }], post: [SaturnFilter { type_: 3, hz: 29.56, db: 0.0, q: 0.287, slope: 1 }, SaturnFilter { type_: 7, hz: 112.92, db: 10.0, q: 3.7741, slope: 1 }, SaturnFilter { type_: 7, hz: 633.62, db: -15.34, q: 0.32621, slope: 1 }, SaturnFilter { type_: 0, hz: 6300.0, db: 0.0, q: 4.5, slope: 1 }],
    },
    SaturnStyle {
        curve: 11, power: 1.0, neg_scale: 1.0, drive_lo_db: -40.0, drive_hi_db: 70.0, ref_db: 0.0, trim_db: -34.0,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 4,
        pre: [SaturnFilter { type_: 3, hz: 60.0, db: 0.0, q: 1.3, slope: 1 }, SaturnFilter { type_: 7, hz: 679.51, db: 30.0, q: 0.32998, slope: 1 }, SaturnFilter { type_: 7, hz: 3682.0, db: -17.37, q: 1.8394, slope: 1 }, SaturnFilter { type_: 0, hz: 6828.6, db: 0.0, q: 5.137, slope: 1 }], post: [SaturnFilter { type_: 3, hz: 41.5, db: 0.0, q: 10.5, slope: 1 }, SaturnFilter { type_: 7, hz: 353.8, db: 14.21, q: 1.384, slope: 1 }, SaturnFilter { type_: 7, hz: 1746.5, db: 12.18, q: 1.9139, slope: 1 }, SaturnFilter { type_: 0, hz: 5284.3, db: 0.0, q: 4.86, slope: 1 }],
    },
    SaturnStyle {
        curve: 0, power: 1.0, neg_scale: 0.5, drive_lo_db: -12.0, drive_hi_db: 92.0, ref_db: -12.0, trim_db: -12.0,
        dynamic_knee: 0, amp: 0, pres: 4, posts: 3,
        pre: [SaturnFilter { type_: 2, hz: 26.0, db: -30.0, q: 5.3551, slope: 1 }, SaturnFilter { type_: 7, hz: 120.0, db: 7.65, q: 8.1289, slope: 1 }, SaturnFilter { type_: 7, hz: 525.83, db: 14.14, q: 0.78159, slope: 1 }, SaturnFilter { type_: 0, hz: 2688.0, db: 0.0, q: 5.582, slope: 1 }], post: [SaturnFilter { type_: 2, hz: 60.0, db: 18.0, q: 1.0, slope: 1 }, SaturnFilter { type_: 7, hz: 187.0, db: 12.0, q: 7.5425, slope: 1 }, SaturnFilter { type_: 7, hz: 1200.0, db: 10.0, q: 1.8856, slope: 1 }, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 7, power: 1.0, neg_scale: 1.0, drive_lo_db: -48.0, drive_hi_db: 0.0, ref_db: -11.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 8, power: 1.0, neg_scale: 1.0, drive_lo_db: -6.0, drive_hi_db: 24.0, ref_db: -18.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 2, power: 1.0, neg_scale: 1.0, drive_lo_db: -2.0, drive_hi_db: 72.0, ref_db: -32.0, trim_db: 3.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 4, power: 1.0, neg_scale: 1.0, drive_lo_db: -18.0, drive_hi_db: 6.0, ref_db: -10.0, trim_db: 0.0,
        dynamic_knee: 1, amp: 0, pres: 2, posts: 3,
        pre: [SaturnFilter { type_: 2, hz: 100.0, db: -2.75, q: 0.3, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: 3.0, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 3, hz: 10.0, db: 0.0, q: 1.0, slope: 0 }, SaturnFilter { type_: 2, hz: 100.0, db: 3.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 5, hz: 10000.0, db: -2.75, q: 0.3, slope: 1 }, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 4, power: 1.0, neg_scale: 1.0, drive_lo_db: -12.0, drive_hi_db: 20.0, ref_db: -17.0, trim_db: 0.0,
        dynamic_knee: 1, amp: 0, pres: 1, posts: 2,
        pre: [SaturnFilter { type_: 5, hz: 8000.0, db: 0.75, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 3, hz: 15.0, db: 0.0, q: 1.0, slope: 0 }, SaturnFilter { type_: 2, hz: 100.0, db: 0.5, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 4, power: 1.0, neg_scale: 1.0, drive_lo_db: -8.0, drive_hi_db: 36.0, ref_db: -22.0, trim_db: -0.2,
        dynamic_knee: 1, amp: 0, pres: 1, posts: 3,
        pre: [SaturnFilter { type_: 2, hz: 80.0, db: -2.0, q: 0.3, slope: 1 }, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 3, hz: 30.0, db: 0.0, q: 0.8, slope: 1 }, SaturnFilter { type_: 2, hz: 60.0, db: 6.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 5, hz: 8000.0, db: 1.0, q: 0.3, slope: 1 }, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 8, power: 1.0, neg_scale: 1.0, drive_lo_db: -3.46, drive_hi_db: 24.0, ref_db: -20.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 4, power: 1.0, neg_scale: 1.0, drive_lo_db: -12.0, drive_hi_db: 42.0, ref_db: -24.0, trim_db: -0.2,
        dynamic_knee: 1, amp: 0, pres: 3, posts: 3,
        pre: [SaturnFilter { type_: 2, hz: 100.0, db: -8.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 7, hz: 2200.0, db: 12.0, q: 1.24, slope: 1 }, SaturnFilter { type_: 5, hz: 4000.0, db: -8.0, q: 1.0, slope: 1 }, SaturnFilter::NONE], post: [SaturnFilter { type_: 2, hz: 100.0, db: 8.0, q: 0.3, slope: 1 }, SaturnFilter { type_: 7, hz: 2200.0, db: -12.0, q: 1.24, slope: 1 }, SaturnFilter { type_: 5, hz: 4000.0, db: 8.0, q: 1.0, slope: 1 }, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 8, power: 1.0, neg_scale: 1.0, drive_lo_db: -3.46, drive_hi_db: 24.0, ref_db: -20.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 13, power: 1.0, neg_scale: 1.0, drive_lo_db: 0.0, drive_hi_db: 75.0, ref_db: -32.0, trim_db: -1.5,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 2,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter { type_: 2, hz: 100.0, db: 7.0, q: 0.41585, slope: 1 }, SaturnFilter { type_: 3, hz: 24.0, db: 0.0, q: 1.0, slope: 3 }, SaturnFilter::NONE, SaturnFilter::NONE],
    },
    SaturnStyle {
        curve: 6, power: 1.0, neg_scale: 1.0, drive_lo_db: 0.0, drive_hi_db: 24.0, ref_db: -24.0, trim_db: 0.0,
        dynamic_knee: 0, amp: 0, pres: 0, posts: 0,
        pre: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE], post: [SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE, SaturnFilter::NONE],
    },
];
