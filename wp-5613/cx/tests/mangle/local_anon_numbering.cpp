// Mangling differential (WP-4263 Stage 1, row 40): unnamed-tag mangling
// numbers for function-local and class-member unnamed classes/enums with and
// without typedef names for linkage, in both externally visible and internal
// functions (verified against clang 19 and 22 on aarch64 and x86_64).

template <int N, class T> int take(T) { return N; }

// Function template (externally visible): typedef-named and plain unnamed tags
// share the function's unnamed-tag counter (`1A`, `Ut0_`, `1B_1`, `Ut2_`).
template <class T> int row40_tmpl() {
  typedef struct { int x; } A;
  struct { int x; } u1;
  typedef struct { int x; } B;
  struct { int x; } u2;
  return take<1>(A{}) + take<2>(u1) + take<3>(B{}) + take<4>(u2);
}

// Inline function with plain unnamed tag first (`Ut_`, `1A_0`, `Ut1_`, `1B_2`).
inline int row40_inline_u_first() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}

// Inline function mixing anonymous union, typedef enum, unnamed struct, typedef
// struct, and unnamed enum (all share one unnamed-tag counter).
inline int row40_inline_mixed() {
  union {
    int a;
    float b;
  };
  a = 1;
  typedef enum { E1 } EA;
  struct { int x; } u1;
  typedef struct { int x; } B;
  enum { E2 } eu2 = E2;
  return a + take<1>(EA{}) + take<2>(u1) + take<3>(B{}) + take<4>(eu2);
}

// Non-inline function: plain unnamed tags lack external linkage (`$_N`) and do
// not advance the counter for typedef-named unnamed local tags (`1A`, `1B_0`).
int row40_noninline() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}

// Internal-linkage functions (`static`, `static inline`, unnamed namespace,
// template instantiated with an unnamed-namespace type): same rule (`1A`, `1B_0`).
static int row40_static() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}

static inline int row40_static_inline() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}

namespace {
struct Priv {};
inline int row40_anon_ns_inline() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}
} // namespace

template <class T> int row40_tmpl_priv() {
  struct { int x; } u1;
  typedef struct { int x; } A;
  struct { int x; } u2;
  typedef struct { int x; } B;
  return take<1>(u1) + take<2>(A{}) + take<3>(u2) + take<4>(B{});
}

// Class scope: typedef-named unnamed member structs do NOT consume `Ut_`
// numbers (`N10Row40Class1AE`, `N10Row40ClassUt_E`, `N10Row40Class1BE`,
// `N10Row40ClassUt0_E`).
struct Row40Class {
  typedef struct { int x; } A;
  struct { int x; } u1;
  typedef struct { int x; } B;
  struct { int x; } u2;
};

int use_row40() {
  Row40Class c{};
  return row40_tmpl<int>() + row40_inline_u_first() + row40_inline_mixed() +
         row40_noninline() + row40_static() + row40_static_inline() +
         row40_anon_ns_inline() + row40_tmpl_priv<Priv>() +
         take<1>(Row40Class::A{}) + take<2>(c.u1) + take<3>(Row40Class::B{}) +
         take<4>(c.u2);
}
