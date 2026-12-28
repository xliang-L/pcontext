//! Lightweight bilingual query expansion for interactive recall. These terms
//! only rank existing, approved lessons. They never generate or classify memory.
//! Require at least two independent concepts; a common verb alone is not a match.
const CONCEPTS: &[&[&str]] = &[
    &[
        "发布", "上线", "发版", "上架", "打包", "release", "launch", "ship", "publish",
    ],
    &[
        "验证", "实测", "测试", "验收", "回归", "test", "tests", "testing", "verify", "qa",
    ],
    &[
        "真机",
        "手机",
        "移动端",
        "设备",
        "实机",
        "device",
        "mobile",
        "phone",
        "android",
        "ios",
    ],
    &["游戏", "手游", "端游", "game", "gaming"],
    &[
        "浏览器",
        "网页",
        "页面",
        "网站",
        "站点",
        "browser",
        "website",
        "web",
    ],
    &[
        "帧率",
        "性能",
        "卡顿",
        "流畅",
        "performance",
        "fps",
        "latency",
    ],
    &["构建", "编译", "build", "compile", "bundle"],
    &["提交", "合并", "推送", "commit", "merge", "push"],
    &["审查", "评审", "复核", "审阅", "review", "reviews"],
    &["部署", "生产环境", "deploy", "deployment", "production"],
    &["迁移", "升级", "migration", "migrate", "upgrade"],
    &["回滚", "回退", "还原", "rollback", "revert", "restore"],
    &["备份", "快照", "backup", "snapshot"],
    &["数据表", "数据库", "db", "database", "sql"],
    &["接口", "端点", "api", "endpoint"],
    &[
        "依赖",
        "包管理",
        "安装包",
        "dependencies",
        "packages",
        "install",
    ],
    &["单测", "单元测试", "unit"],
    &["翻译", "译文", "translate", "translation"],
    &["写作", "撰写", "起草", "写稿", "write", "draft"],
    &["邮件", "邮箱", "电子信", "email", "mail"],
    &["汇报", "周报", "月报", "报告", "report"],
    &[
        "总结",
        "摘要",
        "概要",
        "结论",
        "要点",
        "summary",
        "summarize",
        "conclusion",
    ],
    &[
        "依据",
        "证据",
        "出处",
        "来源",
        "evidence",
        "citations",
        "sources",
    ],
    &["行程", "出差", "出行", "旅行", "旅游", "trip", "travel"],
    &[
        "订票", "订房", "预订", "预定", "预约", "book", "booking", "reserve",
    ],
    &["机票", "飞机", "航班", "飞行", "flight", "flights", "plane"],
    &["高铁", "火车", "列车", "铁路", "动车", "train", "rail"],
    &["住宿", "酒店", "宾馆", "客房", "住店", "hotel", "lodging"],
    &["座位", "选座", "座席", "seat", "seating"],
    &[
        "餐厅",
        "点菜",
        "吃饭",
        "点餐",
        "饮食",
        "外卖",
        "food",
        "meal",
        "restaurant",
    ],
];

pub(super) fn concepts(text: &str) -> u64 {
    let mut flags = 0u64;
    let normalized = text.to_ascii_lowercase();
    let words: std::collections::HashSet<_> = normalized
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    for (index, group) in CONCEPTS.iter().enumerate() {
        if group.iter().any(|term| {
            if term.is_ascii() {
                words.contains(term)
            } else {
                normalized.contains(term)
            }
        }) {
            flags |= 1 << index;
        }
    }
    flags
}

/// Quoting an operation for translation is not a request to perform that operation.
pub(super) fn translation(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["翻译", "译成", "译为", "translate ", "translation "]
        .iter()
        .any(|w| text.contains(w))
}
