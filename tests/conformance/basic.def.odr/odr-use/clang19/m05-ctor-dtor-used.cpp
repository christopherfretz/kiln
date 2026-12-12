// WP-5133 odr-use matrix, M05 (used twin): [basic.def.odr]/9, [class.dtor]/15: the constructors and destructors an object's initialization and destruction select.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m05-ctor-dtor-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct S { S(); S(int); ~S(); };
struct M { M(); ~M(); };
struct Base { Base(); ~Base(); };
struct Der : Base { Der(); M m; };
Der::Der() {}
struct Arr { Arr(); ~Arr(); };
struct Arg { Arg(); Arg(const Arg &); ~Arg(); };
void take(Arg);
struct Thr { Thr(); Thr(const Thr &); ~Thr(); };
struct Stat { Stat(); ~Stat(); };
struct NsObj { NsObj(); ~NsObj(); };
NsObj ns_obj;
struct Del { Del(int); Del(); };
Del::Del() : Del(1) {}
struct Inh : S { using S::S; };
void user() {
  S local;
  S(2);
  Arr arr[2];
  Arg a;
  take(a);
  try {
    throw Thr();
  } catch (Thr t) {
  }
  static Stat st;
  Inh i(3);
}
