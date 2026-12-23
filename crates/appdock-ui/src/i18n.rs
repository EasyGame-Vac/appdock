//! UI 层国际化薄封装：`text` 自动按当前语言翻译中文源文，新增代码可直接用 key API。

pub use appdock_i18n::{
    LocaleInfo, apply_language_pref, available_locales, current_locale, export_template,
    init as init_i18n, is_source_locale, load_plugin_locale_packs, locale_display_name,
    normalize_tag, reload_external, t, tf, tr, tr_owned, trf,
};

/// Rune `text` 的可翻译版本：静态中文源文自动查当前语言表，缺失时回退源文。
pub fn text(content: impl Into<String>) -> rune::El {
    rune::text(appdock_i18n::tr_owned(content.into()))
}
