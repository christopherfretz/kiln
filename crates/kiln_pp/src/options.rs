//! Preprocessor options.

use kiln_lex::{CStd, LexOptions, Std};

/// Which clang release's answers kiln reproduces (`-fclang-compat=<major>`,
/// spec/pp.md "clang compatibility level"): the version predefines
/// (`__clang_major__`, `__VERSION__`, ...), the other non-`__cpp_*`
/// predefined macros that differ between the releases, and the
/// `__has_builtin` / `__has_feature` / `__has_extension` /
/// `__has_attribute` / `__has_cpp_attribute` / `__is_identifier`
/// answers. The `__cpp_*` feature-test macros follow kiln's own feature
/// status, not this level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClangCompat {
    /// clang 19.1.7.
    Clang19,
    /// clang 22.1.8 (the default, as the driver's `-fclang-compat`).
    #[default]
    Clang22,
}

impl ClangCompat {
    /// Every level, oldest first.
    pub const ALL: [ClangCompat; 2] = [ClangCompat::Clang19, ClangCompat::Clang22];

    /// The level for clang major version `major`, if kiln models it.
    pub fn from_major(major: u32) -> Option<ClangCompat> {
        ClangCompat::ALL.into_iter().find(|c| c.major() == major)
    }

    /// The clang major version (`19`, `22`).
    pub fn major(self) -> u32 {
        match self {
            ClangCompat::Clang19 => 19,
            ClangCompat::Clang22 => 22,
        }
    }

    /// The full clang version (`19.1.7`, `22.1.8`): `__clang_major__`,
    /// `__clang_minor__` and `__clang_patchlevel__` joined, and what the
    /// driver's `-dumpversion` prints (WP-920).
    pub fn version(self) -> &'static str {
        match self {
            ClangCompat::Clang19 => "19.1.7",
            ClangCompat::Clang22 => "22.1.8",
        }
    }
}

/// The standard library the driver selected, for the note after a
/// missing `#include <meta>` at C++26 (WP-1210, spec/pp.md "Missing
/// `<meta>`"): `<meta>` (P2996) ships only with GCC 16.1's libstdc++.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaHintLib {
    /// `-stdlib=libc++`, which has no `<meta>`.
    LibCxx,
    /// libstdc++ from the GCC installation at `dir`, version `version`.
    Gcc {
        /// The installation directory (`<prefix>/lib/gcc/<triple>/<v>`).
        dir: String,
        /// Its version directory name (`14`).
        version: String,
    },
    /// libstdc++, but no GCC installation was found.
    NoGcc,
}

/// What the note after a missing `#include <meta>` says (WP-1210).
#[derive(Clone, Debug)]
pub struct MetaHint {
    /// The selected library.
    pub lib: MetaHintLib,
    /// Looks for a GCC 16 installation on `PATH`: its `--gcc-toolchain`
    /// prefix and the executable that reported it (`g++-16`). Called
    /// only when the note is emitted, never on a successful compile.
    pub probe: MetaProbe,
}

/// [`MetaHint::probe`]: a function the driver gives (it knows the
/// environment the search runs in).
#[derive(Clone)]
pub struct MetaProbe(pub std::sync::Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>);

impl std::fmt::Debug for MetaProbe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MetaProbe(..)")
    }
}

/// Which tables [`crate::PpRecord`] keeps (`PpOptions::pp_record_scope`,
/// spec/pp.md "Preprocessing record", WP-3729).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum PpRecordScope {
    /// Every table: definitions, expansions, arguments, `#undef`s, made-token
    /// operands, condition reads, queries, push/pop events, inclusions,
    /// skipped-group inclusions, conditionals, `#pragma once`, `#embed`
    /// resources, and declaration-image imports.
    #[default]
    Full,
    /// File and conditional structure only: inclusions (with instances and
    /// `#embed` resources), skipped-group inclusions, conditionals (with
    /// `enclosing` / `cond_at`), `#pragma once`, and declaration-image
    /// imports (for `inclusion_of`). Macro definitions, expansions,
    /// arguments, `#undef`s, entries, aliases, made-token operands, condition
    /// reads, queries, and push/pop events are not recorded.
    Structure,
}

impl PpRecordScope {
    /// True for [`PpRecordScope::Full`].
    pub const fn is_full(self) -> bool {
        matches!(self, PpRecordScope::Full)
    }

    /// True for [`PpRecordScope::Structure`].
    pub const fn is_structure(self) -> bool {
        matches!(self, PpRecordScope::Structure)
    }

    /// The CLI spelling (`"full"` or `"structure"`).
    pub const fn name(self) -> &'static str {
        match self {
            PpRecordScope::Full => "full",
            PpRecordScope::Structure => "structure",
        }
    }
}

/// Shadow preprocessing ([`PpOptions::shadow`], spec/pp.md "Shadow
/// preprocessing", WP-3906): the files a client may change (*volatile*),
/// and how far an unknown rebinding is assumed to reach.
#[derive(Clone, Debug)]
pub struct Shadow {
    /// Classifies each file included or entered (asked once per file and
    /// spelling): `true` for a volatile file. The predefines buffer is
    /// stable without asking.
    pub volatile: VolatileFn,
    /// What an unknown rebinding at a mention may do to the macro stacks.
    pub havoc: Havoc,
    /// Command-line `-D`/`-U` may differ too (V4). Reserved: param roots
    /// are not computed yet.
    pub params: bool,
}

impl Shadow {
    /// Shadow preprocessing with `volatile` as the classifier, the
    /// default havoc mode and no params.
    pub fn new(volatile: VolatileFn) -> Shadow {
        Shadow { volatile, havoc: Havoc::default(), params: false }
    }
}

/// The volatile-file classifier of a [`Shadow`]. It is asked for each
/// spelling a file is reached by (each lookup's path, possibly through a
/// symbolic link or `..`), once per file and spelling; one `true` makes
/// the file volatile for the rest of the run. A file entered as stable
/// that a later spelling makes volatile marks the record
/// `SHADOW_INCOMPLETE` (that instance was not followed as volatile), so
/// match by identity where spellings can differ: canonicalize names and
/// roots, or compare the file system's file identities. A file the
/// classifier cannot tie to a volatile root is stable, and the client
/// names such files itself: a hard link into a volatile directory reached
/// only by its other name, and the target of a symbolic link inside a
/// volatile directory (`own/k.h -> ../dep/k.h`) reached only by its own
/// path (`dep/k.h`).
#[derive(Clone)]
pub struct VolatileFn(pub std::sync::Arc<dyn Fn(&ShadowFile<'_>) -> bool + Send + Sync>);

impl std::fmt::Debug for VolatileFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VolatileFn(..)")
    }
}

/// A file the classifier of a [`Shadow`] is asked about.
#[derive(Clone, Copy, Debug)]
pub struct ShadowFile<'a> {
    /// The file.
    pub file: kiln_source::FileId,
    /// The path this lookup found it by (`ResolvedInclude::path`), else
    /// its name (`SourceManager::file_name`).
    pub name: &'a str,
    /// It was entered as a system header.
    pub system: bool,
}

/// The havoc mode of a [`Shadow`] (spec/pp.md "Shadow preprocessing").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Havoc {
    /// `f1`, the hybrid: a havoc from stable text that may run in a
    /// variant (a skipped group of a diverged conditional, a taint window)
    /// is strict as [`Havoc::All`]; a client rebinding at a mention is
    /// stacked (it is assumed not to pop what an earlier rebinding pushed).
    #[default]
    F1,
    /// `all`, the strict mode: every havoc makes every name re-bound
    /// since the first havoc unknown.
    All,
}

impl Havoc {
    /// The CLI spelling (`"f1"` or `"all"`).
    pub const fn name(self) -> &'static str {
        match self {
            Havoc::F1 => "f1",
            Havoc::All => "all",
        }
    }
}

/// Options of one preprocessor run.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug)]
pub struct PpOptions {
    /// Language standard (affects the lexer, `#elifdef`, `#warning`,
    /// `__VA_OPT__`, module directives).
    pub std: Std,
    /// The C standard when the input is C (`None`: C++); passed to the
    /// lexer ([`LexOptions::c`]; spec/driver.md "Language mode").
    pub c: Option<CStd>,
    /// A GNU dialect (`-std=gnuNN`); passed to the lexer
    /// ([`LexOptions::gnu`]).
    pub gnu: bool,
    /// `-trigraphs`.
    pub trigraphs: bool,
    /// Accept `$` in identifiers (clang default: yes).
    pub dollar_in_identifiers: bool,
    /// `-C`: keep comments in the output (they reach [`crate::Preprocessor::next`]
    /// as `TokKind::Comment` tokens, except inside directives).
    pub keep_comments: bool,
    /// The output is preprocessed text (`-E`, `-M`): strict C89 lexes `//`
    /// as two `/` tokens there ([`LexOptions::preprocessed_output`]).
    pub preprocessed_output: bool,
    /// `-CC`: implies `-C`, and also keeps comments inside macro
    /// arguments. (Comments in `#define` bodies are not retained yet:
    /// clang keeps them, rewriting `//` comments as `/* */`.)
    pub keep_macro_comments: bool,
    /// Text of the predefines buffer: `#define` lines for the target and
    /// language (normally `resource/predefines/<triple>.<std>.txt`), read
    /// before the main file as clang's `<built-in>` buffer. `__cplusplus`
    /// comes from here.
    pub predefines: String,
    /// `-D name` / `-D name=value`, in command-line order (interleaved with
    /// `undefines` by the driver if order matters; here defines go first).
    pub defines: Vec<(String, Option<String>)>,
    /// `-U name`.
    pub undefines: Vec<String>,
    /// `#include` nesting limit (clang: 200).
    pub max_include_depth: u32,
    /// Fixed `__DATE__` and `__TIME__` spellings (without quotes), for
    /// reproducible output. `None` uses the current time.
    pub reproducible_time: Option<(String, String)>,
    /// Fixed `__TIMESTAMP__` spelling (without quotes). `None` spells the
    /// current file's modification time in local time (`tz`), clang's
    /// `asctime`-style `Sun Nov 22 21:05:00 2026`; a buffer that is no
    /// file on disk has time 0 (as clang's standard input); a file whose
    /// time cannot be read gives `??? ??? ?? ??:??:?? ????` (WP-2331).
    pub timestamp: Option<String>,
    /// The `TZ` environment variable's value, the zone of `__TIMESTAMP__`'s
    /// local time as the C library's `localtime` reads it (`None`: unset,
    /// `/etc/localtime`; spec/pp.md "Builtin macros").
    pub tz: Option<String>,
    /// `-freflection`: lex the P2996 tokens `^^`, `[:`, `:]` (C++26).
    pub reflection: bool,
    /// Modules enabled (C++20 and later, not with `-E`): module and import
    /// directives are consumed and imports performed (spec/modules.md).
    pub modules: Option<crate::ModuleOptions>,
    /// The parser runs on this stream: pragmas whose parser handlers expand
    /// macros in clang (`pack`, `comment`, `unused`, `weak`, `options align`,
    /// `align`, `redefine_extname`, `ms_struct`, `float_control`,
    /// `STDC FENV_ROUND`, `clang attribute`, `clang fp`, `clang optimize`,
    /// `clang max_tokens_here`, `clang max_tokens_total`, and the loop hints
    /// `unroll`, `nounroll`, `unroll_and_jam`, `nounroll_and_jam`,
    /// `GCC unroll`, `GCC nounroll`, `clang loop`) macro-expand their tokens
    /// lazily, stopping where clang's handler stops so unconsumed trailing
    /// tokens are discarded unexpanded; `-E` keeps them unexpanded (and expands
    /// `omp` only under `-E`, not during compilation without `-fopenmp`;
    /// spec/parse.md "Loop hints").
    pub parser_pragmas: bool,
    /// `-f[no-]char8_t`: a `u8` character literal in `#if` is unsigned
    /// as `char8_t` (`None`: from C++20 on).
    pub char8: Option<bool>,
    /// `-MG`: an `#include` whose file is not found is skipped without
    /// an error (clang `SetSuppressIncludeNotFoundError`); the dependency
    /// callbacks still see it.
    pub suppress_include_not_found: bool,
    /// `-dD`: queue a [`crate::Marker::Define`] / [`crate::Marker::Undef`]
    /// for every `#define` / `#undef` (the `-E` printer prints them).
    pub dump_defines: bool,
    /// `-dI`: queue a [`crate::Marker::Include`] for every `#include`,
    /// `#include_next` and `#import`.
    pub dump_includes: bool,
    /// The main file is a header (clang `LangOptions::IsHeaderFile`: a
    /// `-x c++-header` input being precompiled, WP-1023): `#pragma once`
    /// in it is not `-Wpragma-once-outside-header`.
    pub main_is_header: bool,
    /// Set by the driver at C++26: an angled `#include <meta>` that is
    /// not found gets a note naming the selected library (WP-1210).
    pub meta_hint: Option<MetaHint>,
    /// `-fclang-compat=19`: decode `#if` character literals with clang
    /// 19's escape rules (`LiteralOptions::clang19_escapes`; an empty
    /// `\x{}` leaves its `}`, WP-1268).
    pub clang19_escapes: bool,
    /// Assembler-with-cpp (clang `LangOptions::AsmPreprocessor`; a `.S`
    /// input): `#` followed by anything that is not a directive is passed
    /// through as text (with its line), `# <number>` is a line marker only
    /// in the predefines buffer, `#` before a non-parameter in a
    /// function-like macro body is kept as an ordinary token, and the
    /// lexer's [`LexOptions::asm`] rules apply (spec/pp.md
    /// "Assembler-with-cpp").
    pub asm: bool,
    /// Digraphs are tokens ([`LexOptions::digraphs`]). Default: `true`;
    /// off only for strict C89 (WP-1331).
    pub digraphs: bool,
    /// Keep the preprocessing record ([`crate::Preprocessor::record`],
    /// spec/pp.md "Preprocessing record"). Default: off. Changes no token,
    /// diagnostic or location.
    pub pp_record: bool,
    /// Which tables the preprocessing record keeps when [`Self::pp_record`]
    /// is on (spec/pp.md "Preprocessing record", WP-3729). Default:
    /// [`PpRecordScope::Full`].
    pub pp_record_scope: PpRecordScope,
    /// When [`Self::pp_record`] is on, resolve header-name operands of
    /// [`crate::SkippedInclusion`] directives against the TU's header-search
    /// state without perturbing preprocessor, callback, observer, lookup-log,
    /// or diagnostic state (spec/pp.md "Preprocessing record", WP-3865).
    /// Default: off (zero filesystem lookups and zero extra allocations).
    pub pp_record_resolve_skipped: bool,
    /// Keep the builtin-macro literal table
    /// ([`crate::Preprocessor::builtin_literal_of`], spec/pp.md "Builtin
    /// macros", WP-2821): which builtin macro made each token that is a
    /// builtin's result, or was pasted or stringized from one. Default:
    /// off (nothing is stored). Changes no token, diagnostic or location.
    pub builtin_literals: bool,
    /// Shadow preprocessing (spec/pp.md "Shadow preprocessing", WP-3906):
    /// every condition and inclusion read in the preprocessing record
    /// says whether it may differ in a build without the volatile files'
    /// directives. Implies [`Self::pp_record`] with
    /// [`PpRecordScope::Full`]. Default: off. Changes no token,
    /// diagnostic or location.
    pub shadow: Option<Shadow>,
    /// Sorted byte offsets inside [`Self::predefines`] right after each
    /// `#include` ending a replayed PCH prefix in a single or chained PCH
    /// (`-fno-kiln-pch-snapshot`, WP-4099). Empty unless replaying a PCH;
    /// cleared by [`crate::Preprocessor::snap_restore`].
    pub pch_replay_end_offsets: Vec<u32>,
    /// Record every `#` directive (active and inside skipped conditional
    /// groups) and every `_Pragma(...)` operator in execution order
    /// ([`crate::Preprocessor::observed_directives`], WP-3994). Default: off.
    /// Changes no token, diagnostic, or location.
    pub record_directives: bool,
}

impl PpOptions {
    /// Defaults for `std`: no predefines, clang's limits.
    pub fn new(std: Std) -> PpOptions {
        PpOptions {
            std,
            c: None,
            gnu: false,
            trigraphs: false,
            dollar_in_identifiers: true,
            keep_comments: false,
            preprocessed_output: false,
            keep_macro_comments: false,
            predefines: String::new(),
            defines: Vec::new(),
            undefines: Vec::new(),
            max_include_depth: 200,
            reproducible_time: None,
            timestamp: None,
            tz: None,
            reflection: false,
            modules: None,
            parser_pragmas: false,
            char8: None,
            suppress_include_not_found: false,
            dump_defines: false,
            dump_includes: false,
            main_is_header: false,
            meta_hint: None,
            clang19_escapes: false,
            asm: false,
            digraphs: true,
            pp_record: false,
            pp_record_scope: PpRecordScope::Full,
            pp_record_resolve_skipped: false,
            builtin_literals: false,
            shadow: None,
            pch_replay_end_offsets: Vec::new(),
            record_directives: false,
        }
    }

    /// The lexer options these options imply.
    pub fn lex_options(&self) -> LexOptions {
        let mut o = LexOptions::new(self.std);
        o.c = self.c;
        o.gnu = self.gnu;
        o.trigraphs = self.trigraphs;
        o.dollar_in_identifiers = self.dollar_in_identifiers;
        o.keep_comments = self.keep_comments || self.keep_macro_comments;
        o.reflection = self.reflection;
        o.preprocessed_output = self.preprocessed_output;
        o.clang19 = self.clang19_escapes;
        o.asm = self.asm;
        o.digraphs = self.digraphs;
        o
    }

    /// True for C++20 and later.
    pub fn cxx20(&self) -> bool {
        self.std >= Std::Cxx20
    }
}

impl Default for PpOptions {
    fn default() -> Self {
        PpOptions::new(Std::Cxx26)
    }
}
