use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

/// 当前发布版本标签（跨平台正式版：支持 Windows 与 macOS）
pub const APP_VERSION_TAG: &str = "v1.0.0";
/// 用户反馈邮箱
pub const FEEDBACK_EMAIL: &str = "sleepworldwide.official@gmail.com";

/// 启动器界面语言
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    ZhCn,
    EnUs,
}

impl Language {
    pub fn display_name(self) -> &'static str {
        match self {
            Language::ZhCn => "简体中文",
            Language::EnUs => "English",
        }
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

/// 设置当前全局界面语言
pub fn set_current(lang: Language) {
    let val = match lang {
        Language::ZhCn => 0,
        Language::EnUs => 1,
    };
    CURRENT_LANG.store(val, Ordering::Relaxed);
}

/// 获取当前全局界面语言
pub fn current() -> Language {
    if CURRENT_LANG.load(Ordering::Relaxed) == 1 {
        Language::EnUs
    } else {
        Language::ZhCn
    }
}

/// 当前是否为英文模式
pub fn is_en() -> bool {
    current() == Language::EnUs
}

/// 按当前语言返回对应文案
#[inline]
pub fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if is_en() {
        en
    } else {
        zh
    }
}

/// 16 句中英对照文艺诗意简介（每次启动自动轮换，绝不与上次重复）
pub const POETIC_TAGLINES: &[(&str, &str)] = &[
    (
        "暮色垂落星野，于方寸像素间筑起心中旷野。",
        "Where twilight meets starlight, shape vast worlds one block at a time.",
    ),
    (
        "每一颗点亮的暮星，都是通往未知群系的航标。",
        "Every kindled evening star marks a passage to uncharted biomes.",
    ),
    (
        "轻舟已过群山雾，落日余晖照远途。",
        "Past mountain mists the quiet craft glides, lit by the fading sun.",
    ),
    (
        "在静止的夜空下，听见风穿过橡树叶与红石脉冲的回响。",
        "Beneath a still night sky, hear wind through oak leaves and redstone pulses.",
    ),
    (
        "以微光为引，以想象为砖，重逢最初那片清晨的草原。",
        "Guided by faint starlight and built from wonder, return to your very first dawn.",
    ),
    (
        "把远方的海、雪顶的峰与檐角的灯火，都装进同一片天空。",
        "Gather distant seas, snowbound peaks, and lantern-lit eaves beneath one sky.",
    ),
    (
        "晚风吹散尘嚣，篝火噼啪作响，新的旅程正从脚下启程。",
        "As dusk sweeps away the noise and campfires crackle, a quiet journey begins.",
    ),
    (
        "不必追赶白昼，暮星升起时，世界恰是温柔的模样。",
        "No need to chase the noon — when the evening star rises, the world turns gentle.",
    ),
    (
        "于萤火与极光之间，写下一首只属于你的方块长诗。",
        "Between fireflies and aurora, compose a quiet poem written in stone and timber.",
    ),
    (
        "铁轨伸向雾色深处，每一次启程都通向尚未命名的风景。",
        "Rails vanish into mist; every departure leads to an unnamed horizon.",
    ),
    (
        "星河倒映在深海神殿的窗棂上，时间在这里放慢了脚步。",
        "Galaxies shimmer across ocean lanterns, where time learns to wander slowly.",
    ),
    (
        "种下一株云杉，点亮一盏提灯，便拥有了整个安稳的黄昏。",
        "Plant a spruce sapling, hang a single lantern, and keep the whole twilight safe.",
    ),
    (
        "风起于青岚之末，星落于寂静之原。",
        "A breeze wakes past the pale ridges; stars settle softly on the quiet plains.",
    ),
    (
        "在无垠的生成算法里，总有一处山谷正等待与你相遇。",
        "Amid infinite terrain, one quiet valley is still waiting to meet you.",
    ),
    (
        "愿你穿越下界烈焰与末地寂夜，归来时家中炉火依旧温暖。",
        "May you cross nether flame and the quiet End, always finding a warm hearth at home.",
    ),
    (
        "晨曦与暮色交替轮回，唯有好奇心让每一块石头有了故事。",
        "Dawns and dusks drift by; curiosity is what turns every block into a story.",
    ),
];

/// 基于时间与进程 ID 选取下一次启动简介索引，严格避开上次索引
pub fn pick_next_tagline_index(last: Option<usize>) -> usize {
    let len = POETIC_TAGLINES.len();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = std::process::id() as u64;
    let mixed = nanos ^ pid.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut idx = (mixed as usize) % len;
    if Some(idx) == last {
        idx = (idx + 1) % len;
    }
    idx
}

/// 按当前界面语言返回对应下标的文艺诗意简介
pub fn tagline_by_index(idx: usize) -> &'static str {
    let (zh, en) = POETIC_TAGLINES[idx % POETIC_TAGLINES.len()];
    tr(zh, en)
}

/// 双语免责声明段落（标题/正文均按 `(zh, en)` 提供）
pub fn disclaimer_paragraphs() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "1. 非官方声明：Vespera（暮星）是一款独立的第三方 Minecraft 启动器，与 Mojang AB、Microsoft 或其任何关联公司均无隶属、授权或赞助关系。Minecraft 是 Mojang AB 的注册商标。",
            "1. Unofficial Notice: Vespera is an independent third-party Minecraft launcher and is NOT affiliated with, endorsed by, or sponsored by Mojang AB, Microsoft, or any of their affiliates. Minecraft is a trademark of Mojang AB.",
        ),
        (
            "2. 账号与凭据安全：微软正版登录通过官方 OAuth / Xbox / Minecraft Services 完成，第三方外置登录遵循 Yggdrasil / authlib-injector 协议。所有令牌仅保存在本机配置目录，启动器绝不上传或保存明文密码。请支持正版游戏并妥善保管个人账号与 API Key。",
            "2. Account & Credential Security: Microsoft sign-in uses official OAuth / Xbox / Minecraft Services endpoints, and third-party sign-in follows the Yggdrasil / authlib-injector protocol. Tokens are stored locally only; plaintext passwords are never saved or uploaded. Please support the official game and safeguard your credentials and API keys.",
        ),
        (
            "3. 第三方内容与 AI 功能风险：模组、光影包、整合包、世界存档、投影原理图及 DeepSeek AI 生成方案均来自第三方社区或用户自备 API 服务，本软件不对其稳定性、兼容性或安全性作担保。安装新内容或批量修改配置前，请务必提前备份重要存档。",
            "3. Third-Party Content & AI Features: Mods, shaders, modpacks, worlds, schematics, and DeepSeek AI-generated plans come from third-party communities or your own API key. Vespera makes no warranty regarding their stability, compatibility, or safety. Always back up important worlds before installing content or applying config changes.",
        ),
        (
            "4. 跨平台版本说明：当前版本 v1.0.0 已支持 Windows 10/11 与 macOS，内置 Intel 与 AMD 平台专属 Minecraft 优化方案。如遇问题或有改进建议，欢迎联系反馈邮箱。",
            "4. Cross-Platform Release: v1.0.0 supports Windows 10/11 and macOS with dedicated Intel and AMD Minecraft optimizations. Please send issues or feedback to the email below.",
        ),
    ]
}
