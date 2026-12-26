use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    MysticMedal,
    CovenantBookmark,
    FriendshipBookmark,
    EpicGear,
    HeroicGear,
    Artifact,
    MolaSeed,
}

impl ItemKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::MysticMedal => "神秘奖牌",
            Self::CovenantBookmark => "圣约书签",
            Self::FriendshipBookmark => "友情书签",
            Self::EpicGear => "史诗装备",
            Self::HeroicGear => "英雄装备",
            Self::Artifact => "工艺品",
            Self::MolaSeed => "摩拉种子",
        }
    }

    pub fn gold_cost(&self) -> Option<u32> {
        match self {
            Self::MysticMedal => Some(280_000),
            Self::CovenantBookmark => Some(184_000),
            Self::MolaSeed => Some(600_000),
            _ => None,
        }
    }
}
