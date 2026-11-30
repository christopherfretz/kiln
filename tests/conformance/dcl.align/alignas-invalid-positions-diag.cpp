// [dcl.align]/1: an alignment-specifier may only be applied to a variable, a
// non-bit-field data member, or a class declaration/definition; it is rejected
// on namespaces (named, inline, unnamed, reopened, nested, alias), functions
// and member functions, parameters, bit-fields (named and unnamed), catch
// variables, typedefs and alias-declarations, enums and enumerators, labels,
// statements, concepts, reference declarators, using-directives/declarations,
// explicit class instantiations, and inside templates (diagnosed once at
// template definition time, not duplicated on instantiation).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Wno-register -ferror-limit=0
//@ diag: 73:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 74:18 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 75:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 76:32 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 78:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 79:26 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 80:11 error "attributes cannot be specified on a nested namespace definition"
//@ diag: 80:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 80:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 81:11 error "attributes cannot be specified on namespace alias"
//@ diag: 83:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 84:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 85:9 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 87:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 88:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 89:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 90:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 91:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 92:11 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 94:9 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 95:15 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 96:15 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 98:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 99:10 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 100:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 101:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 103:32 error "'alignas' attribute cannot be applied to a 'catch' variable"
//@ diag: 103:70 error "'alignas' attribute cannot be applied to a 'catch' variable"
//@ diag: 104:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 105:16 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 106:10 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 107:6 error "'alignas' attribute cannot be applied to an enumeration"
//@ diag: 107:24 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 109:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 110:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 111:20 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 112:3 error "'alignas' attribute cannot be applied to a statement"
//@ diag: 113:3 error "'alignas' attribute cannot be applied to a statement"
//@ diag: 115:3 error "'alignas' attribute cannot be applied to a statement"
//@ diag: 116:3 error "'alignas' attribute cannot be applied to a statement"
//@ diag: 118:29 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 120:7 error "'alignas' attribute cannot be applied to types"
//@ diag: 121:8 error "'alignas' attribute cannot be applied to types"
//@ diag: 122:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 123:1 warning "ISO C++ does not allow an attribute list to appear here"
//@ diag: 123:1 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 124:12 warning "ISO C++ does not allow an attribute list to appear here"
//@ diag: 124:12 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 126:17 error "an attribute list cannot appear here"
//@ diag: 128:27 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 129:38 error "'alignas' attribute cannot be applied to a function parameter"
//@ diag: 131:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 132:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 133:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 136:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 137:3 error "'alignas' attribute cannot be applied to a bit-field"
//@ diag: 138:3 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 140:35 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 141:37 error "'alignas' attribute only applies to variables, data members and tag types"
//@ diag: 142:34 error "'alignas' attribute cannot be applied to a statement"
namespace alignas(8) N {}
inline namespace alignas(8) IN {}
namespace alignas(8) {}
namespace W { inline namespace alignas(8) {} }
namespace R { int x; }
namespace alignas(8) R {}
namespace [[deprecated]] alignas(8) DN {}
namespace alignas(8) A::B {}
namespace alignas(8) M = R;

alignas(8) void f1();
alignas(8) void f2() {}
void f3 alignas(8) ();
struct MF {
  alignas(8) void m1();
  alignas(8) static void m2();
  alignas(8) MF();
  alignas(8) ~MF();
  alignas(8) operator int();
  void m3 alignas(8) ();
};
void fp(alignas(8) int x);
void fq(int x alignas(8));
auto lam = [](alignas(8) int x) { (void)x; };
struct BF {
  alignas(8) int b1 : 4;
  int b2 alignas(8) : 4;
  alignas(8) int : 4;
  alignas(8) int : 0;
};
void f_catch() { try {} catch (alignas(8) int e) { (void)e; } catch (alignas(8) long) {} }
alignas(8) typedef int T1;
typedef int T2 alignas(8);
using T3 alignas(8) = int;
enum alignas(8) E { EA alignas(8) = 1 };
void f_stmts() {
  alignas(8) L1: ;
  alignas(8) L2: {}
  [[maybe_unused]] alignas(8) L3: ;
  alignas(8) ;
  alignas(8) if (true) {}
  int arr[2]{};
  alignas(8) for (int v : arr) { (void)v; }
  alignas(8) return;
}
template<class T> concept C alignas(8) = true;
int g_var = 0;
int & alignas(8) r1 = g_var;
int && alignas(8) r2 = 1;
alignas(8) using namespace R;
alignas(8) using R::x;
using R::x alignas(8);
template<class T> struct ES {};
template struct alignas(8) ES<int>;

template<class T> void tf(alignas(8) T x) { (void)x; }
template<int N, class T> void tf_dep(alignas(N) T x) { (void)x; }
template<class T> struct TS {
  alignas(8) int bf : 4;
  alignas(8) int : 4;
  alignas(8) void m() {}
};
template<int N> struct TS_dep {
  alignas(N) int bf : 4;
  alignas(N) int : 4;
  alignas(N) void m() {}
};
template<class T> void tlabel() { alignas(8) L: ; }
template<int N> void tlabel_dep() { alignas(N) L: ; }
template<class T> void tstmt() { alignas(8) ; }
void instantiate_templates() {
  tf(1);
  tf_dep<8>(1);
  TS<int> s1;
  s1.m();
  TS_dep<8> s2;
  s2.m();
  tlabel<int>();
  tlabel_dep<8>();
  tstmt<int>();
}
