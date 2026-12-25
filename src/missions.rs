use crate::world;

/// The story runs in this script all the time, and starts each mission as a script of its own (FasterMP,
/// larp-freemode).
pub(crate) const STORY: u32 = 0x5B5E_EFFE;
const LAUNCHER: u32 = 0x96AC_78CC;
/// The missions' scripts by the game's numbers for their names, which TalonEye's gta6coop (GPL-3.0-or-later,
/// script_names.rs) found in the game's files. Others, such as for shops and what happens in the street, run
/// most of the time. A mission missing here isn't noticed: what it holds itself must still be left alone.
const MISSIONS: [u32; 123] = [
    0x0272_4635, 0x054F_6C98, 0x098C_0329, 0x09C6_42EE, 0x0B49_6285, 0x0BB7_6A92, 0x0C55_E763, 0x0CB1_0EF9, 0x0FD9_B621,
    0x0FF6_7B9B, 0x1430_E2EF, 0x1440_7421, 0x15AA_1361, 0x1689_EF4B, 0x1696_6C32, 0x1AD0_9E00, 0x1E18_04F6, 0x2045_3FDE,
    0x2173_4AC6, 0x220B_60AA, 0x22B0_17C9, 0x2327_99FC, 0x274A_038C, 0x2AC6_BEA2, 0x31DB_86D3, 0x3401_D520, 0x3453_30A2,
    0x359B_4F78, 0x3A73_C1AD, 0x3CBE_07F9, 0x3E37_71A3, 0x3EBA_52C6, 0x4049_D28B, 0x41A9_F97B, 0x4A56_CFFE, 0x4B79_E4DD,
    0x4B94_E801, 0x4D27_C0B1, 0x4DEB_9A45, 0x4FA9_B1F3, 0x50D5_CF7B, 0x5418_53B2, 0x54E0_2CA3, 0x557D_0EB1, 0x5BB2_A18D,
    0x5C86_3DD6, 0x5D6C_72C6, 0x5EC5_1E5B, 0x6118_4E47, 0x61C8_E646, 0x695A_2B04, 0x6A13_1547, 0x6AF4_4AE3, 0x6B93_258A,
    0x6BDA_3A96, 0x6CD2_EB87, 0x6D82_EDA9, 0x72E7_3A29, 0x733C_DC85, 0x73E0_C081, 0x78BC_8DD8, 0x7937_EE84, 0x7CB6_78F2,
    0x7DDD_ED1A, 0x7F9B_E28B, 0x8035_BC3A, 0x8747_8AB6, 0x8B52_C44C, 0x8BBF_08B3, 0x8D7A_F5F1, 0x8F03_F4F9, 0x9124_7C37,
    0x92E4_B039, 0x931F_A321, 0x93C2_5F1F, 0x9742_13CC, 0x981E_F5AC, 0x985E_94E6, 0x99A9_4129, 0x9A37_6125, 0x9AC7_79A5,
    0x9BB3_A5AA, 0x9E90_18E1, 0xA06A_51D6, 0xA16A_BC5E, 0xA256_2F78, 0xA284_5437, 0xA6BA_36FB, 0xA715_12E5, 0xB31C_D723,
    0xB398_CA7A, 0xB4A1_4A2F, 0xB5DD_D565, 0xB878_25F4, 0xB898_7E7B, 0xC00B_E7F1, 0xC023_C4EC, 0xC287_757F, 0xC734_C960,
    0xCD3C_3C04, 0xCF48_76EA, 0xD3F1_89B0, 0xD864_7210, 0xD8FD_E5E2, 0xDA75_F60C, 0xDA8B_7054, 0xDE34_3EEE, 0xDF07_EB65,
    0xE011_62B1, 0xE198_6541, 0xE257_DD3C, 0xE991_E78D, 0xEDFB_7F73, 0xEE31_86AF, 0xF024_C932, 0xF6BB_2F8B, 0xF88E_CFB8,
    0xF93F_51FF, 0xFA91_B547, 0xFC53_35B8, 0xFD01_A51A, 0xFD55_9AC6, 0xFEDF_9406,
];

fn on(running: &[u32]) -> Option<String> {
    match running.iter().find(|h| **h == LAUNCHER || MISSIONS.binary_search(h).is_ok()) {
        Some(&LAUNCHER) => Some("a mission is about to start".into()),
        Some(h) => Some(format!("a mission runs: {h:08X}")),
        None if !running.contains(&STORY) => Some("the story's script isn't seen".into()),
        None => None,
    }
}

pub fn why() -> Option<String> {
    on(&world::running())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mission_is_told_from_what_runs_all_the_time() {
        assert!(MISSIONS.is_sorted());
        let world = [0x5B5E_EFFE, 0x9866_AF61, 0x71BD_9CF7, 0x2F44_071A];
        assert_eq!(on(&world), None);
        for mission in [0x4D27_C0B1, 0x72E7_3A29, LAUNCHER] {
            assert!(on(&[&world[..], &[mission]].concat()).is_some_and(|w| w.starts_with("a mission")), "{mission:X}");
        }
        assert!(on(&[]).is_some() && on(&world[1..]).is_some(), "not read right");
        assert!(why().is_some());
    }
}
