// Mangling differential (WP-4122): function-local unnamed classes with and
// without a typedef name for linkage share unnamed-tag numbering and local
// discriminators (`Ut0_`, `1L3_1`), matching clang 19 and 22.

template <class U> int consume(U u) { return u.g(); }

inline int non_template_multi() {
  typedef struct {
    int g() { return 1; }
  } L1;
  struct {
    int g() { return 2; }
  } u2;
  typedef struct {
    int g() { return 3; }
  } L3;
  return L1{}.g() + consume(L1{}) + u2.g() + L3{}.g() + consume(L3{});
}

inline int non_template_single() {
  typedef struct {
    int g() { return 4; }
  } L;
  return L{}.g() + consume(L{});
}

int use() { return non_template_multi() + non_template_single(); }
