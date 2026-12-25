// Variable templates whose attributes are on an earlier declaration than
// the definition. Shared by the tests template-redecl-var-*.cpp (WP-5800).
#ifndef TEMPLATE_REDECL_VARS_H
#define TEMPLATE_REDECL_VARS_H
#define ATTR(...) __attribute__((__VA_ARGS__))

// The first declaration's hold.
template <class T> extern ATTR(aligned(64)) T align_first;
template <class T> T align_first = 1;
template <class T> extern ATTR(aligned(sizeof(T) * 8)) T align_dep;
template <class T> T align_dep = 1;
template <class T> extern ATTR(section("s_first")) T section_first;
template <class T> T section_first = 1;
template <class T> extern ATTR(weak) T weak_first;
template <class T> T weak_first = 1;
template <class T> extern thread_local ATTR(aligned(64)) T tls_first;
template <class T> thread_local T tls_first = 1;
template <class T> extern thread_local ATTR(tls_model("initial-exec")) T model_first;
template <class T> thread_local T model_first = 1;

// A later declaration's, or the definition's after an `extern`
// declaration, do not.
template <class T> extern T align_later;
template <class T> extern ATTR(aligned(64)) T align_later;
template <class T> ATTR(aligned(32)) T align_later = 1;
template <class T> extern ATTR(aligned(8)) T align_both;
template <class T> ATTR(aligned(64)) T align_both = 1;
template <class T> extern T used_later;
template <class T> ATTR(used) T used_later = 1;

// `used` counts only on a definition.
template <class T> extern ATTR(used) const T used_decl;
template <class T> const T used_decl = 1;

// The definition's hold when it is the first declaration.
template <class T> ATTR(aligned(64), used) T only = 1;

// Those of a partial specialization's first declaration; an explicit
// specialization has its own declarations' (all of them), not the
// template's.
template <class T> extern ATTR(aligned(32)) int align_first<T *>;
template <class T> int align_first<T *> = 2;
template <> int align_first<short> = 3;
template <> int section_first<short> = 3;
template <> ATTR(aligned(32)) extern int align_first<char>;
template <> int align_first<char> = 4;

// A member template: its definition's too, the strictest alignment.
struct S {
  template <class T> ATTR(aligned(64)) static T decl;
  template <class T> static T def;
  template <class T> ATTR(aligned(64)) static T both;
  template <class T> ATTR(aligned(32)) static T strict;
  template <class T> ATTR(section("s_decl")) static T sect;
  template <class T> ATTR(section("s_decl")) static T sect_both;
};
template <class T> T S::decl = 1;
template <class T> ATTR(aligned(64), section("s_def"), used) T S::def = 1;
template <class T> ATTR(aligned(8)) T S::both = 1;
template <class T> ATTR(aligned(64)) T S::strict = 1;
template <class T> T S::sect = 1;
template <class T> ATTR(section("s_def")) T S::sect_both = 1;
template <class U> struct O {
  template <class T> ATTR(aligned(64)) static T decl;
  template <class T> static T def;
};
template <class U> template <class T> T O<U>::decl = 1;
template <class U> template <class T> ATTR(aligned(sizeof(U) * 8)) T O<U>::def = 1;
#undef ATTR
#endif
