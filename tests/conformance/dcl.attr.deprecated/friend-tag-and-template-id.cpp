// [dcl.attr.deprecated]/4, [class.friend] (WP-4865): elaborated friend tag
// declarations (`friend struct/class/union X;`, qualified and local-class
// friends) and non-declaring elaborated class template-id references
// (`friend struct TD<char>;`, `struct TD<char> *`) diagnose deprecation
// matching clang 19 and 22, while newly declared hidden friends, friend
// class template declarations (`template<class T> friend struct TD;`),
// injected-class-name friend tags, and uses in deprecated contexts stay
// silent.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 131:17 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 132:10 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 133:16 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 134:16 warning "'OldU' is deprecated: u"
//@ diag: 126:9 note "'OldU' has been explicitly marked deprecated here"
//@ diag: 135:10 warning "'OldU' is deprecated: u"
//@ diag: 126:9 note "'OldU' has been explicitly marked deprecated here"
//@ diag: 136:17 warning "'Fwd' is deprecated: f"
//@ diag: 127:10 note "'Fwd' has been explicitly marked deprecated here"
//@ diag: 137:10 warning "'Fwd' is deprecated: f"
//@ diag: 127:10 note "'Fwd' has been explicitly marked deprecated here"
//@ diag: 138:17 warning "'GnuOld' is deprecated: gnu"
//@ diag: 128:23 note "'GnuOld' has been explicitly marked deprecated here"
//@ diag: 139:10 warning "'GnuOld' is deprecated: gnu"
//@ diag: 128:23 note "'GnuOld' has been explicitly marked deprecated here"
//@ diag: 156:21 warning "'Old' is deprecated: nsold"
//@ diag: 144:12 note "'Old' has been explicitly marked deprecated here"
//@ diag: 157:20 warning "'Old' is deprecated: nsold"
//@ diag: 144:12 note "'Old' has been explicitly marked deprecated here"
//@ diag: 158:14 warning "'Old' is deprecated: nsold"
//@ diag: 144:12 note "'Old' has been explicitly marked deprecated here"
//@ diag: 159:19 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 160:24 warning "'MCls' is deprecated: mcls"
//@ diag: 152:12 note "'MCls' has been explicitly marked deprecated here"
//@ diag: 161:20 warning "'Dns' is deprecated: dns"
//@ diag: 147:13 note "'Dns' has been explicitly marked deprecated here"
//@ diag: 162:20 warning "'Dns' is deprecated: dns"
//@ diag: 147:13 note "'Dns' has been explicitly marked deprecated here"
//@ diag: 162:22 warning "'Both' is deprecated: both"
//@ diag: 149:12 note "'Both' has been explicitly marked deprecated here"
//@ diag: 164:21 warning "'TD<int>' is deprecated: nstd"
//@ diag: 145:30 note "'TD<int>' has been explicitly marked deprecated here"
//@ diag: 165:14 warning "'TD<int>' is deprecated: nstd"
//@ diag: 145:30 note "'TD<int>' has been explicitly marked deprecated here"
//@ diag: 167:24 warning "'MTD<int>' is deprecated: mtd"
//@ diag: 153:30 note "'MTD<int>' has been explicitly marked deprecated here"
//@ diag: 168:17 warning "'MTD<int>' is deprecated: mtd"
//@ diag: 153:30 note "'MTD<int>' has been explicitly marked deprecated here"
//@ diag: 181:17 warning "'Early' is deprecated: later"
//@ diag: 172:10 note "'Early' has been explicitly marked deprecated here"
//@ diag: 182:17 warning "'Later' is deprecated: earlier"
//@ diag: 173:10 note "'Later' has been explicitly marked deprecated here"
//@ diag: 183:17 warning "'Pre' is deprecated: after"
//@ diag: 179:10 note "'Pre' has been explicitly marked deprecated here"
//@ diag: 197:17 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 198:10 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 199:16 warning "'TD<int>' is deprecated: td"
//@ diag: 186:28 note "'TD<int>' has been explicitly marked deprecated here"
//@ diag: 201:17 warning "'OK<int>' is deprecated: spec"
//@ diag: 188:21 note "'OK<int>' has been explicitly marked deprecated here"
//@ diag: 202:10 warning "'OK<int>' is deprecated: spec"
//@ diag: 188:21 note "'OK<int>' has been explicitly marked deprecated here"
//@ diag: 204:17 warning "'Both<char>' is deprecated: prim"
//@ diag: 190:28 note "'Both<char>' has been explicitly marked deprecated here"
//@ diag: 205:17 warning "'Both<int>' is deprecated: expl"
//@ diag: 191:21 note "'Both<int>' has been explicitly marked deprecated here"
//@ diag: 206:17 warning "'Both<int *>' is deprecated: prim"
//@ diag: 190:28 note "'Both<int *>' has been explicitly marked deprecated here"
//@ diag: 211:8 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 212:8 warning "'OK<int>' is deprecated: spec"
//@ diag: 188:21 note "'OK<int>' has been explicitly marked deprecated here"
//@ diag: 221:17 warning "'UOld' is deprecated: uold"
//@ diag: 215:12 note "'UOld' has been explicitly marked deprecated here"
//@ diag: 222:10 warning "'UOld' is deprecated: uold"
//@ diag: 215:12 note "'UOld' has been explicitly marked deprecated here"
//@ diag: 224:17 warning "'UTD<int>' is deprecated: utd"
//@ diag: 216:30 note "'UTD<int>' has been explicitly marked deprecated here"
//@ diag: 225:10 warning "'UTD<int>' is deprecated: utd"
//@ diag: 216:30 note "'UTD<int>' has been explicitly marked deprecated here"
//@ diag: 233:17 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 242:1 warning "'DepTmpl<int>' is deprecated: dt"
//@ diag: 237:28 note "'DepTmpl<int>' has been explicitly marked deprecated here"
//@ diag: 261:19 warning "'Loc' is deprecated: loc"
//@ diag: 259:12 note "'Loc' has been explicitly marked deprecated here"
//@ diag: 262:12 warning "'Loc' is deprecated: loc"
//@ diag: 259:12 note "'Loc' has been explicitly marked deprecated here"
//@ diag: 268:17 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 269:10 warning "'Old' is deprecated: x"
//@ diag: 125:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 270:17 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 271:10 warning "'TD<char>' is deprecated: td"
//@ diag: 186:28 note "'TD<char>' has been explicitly marked deprecated here"
//@ diag: 272:17 warning "'TD<int>' is deprecated: td"
//@ diag: 278:9 note "in instantiation of template class 'ST<int>' requested here"
//@ diag: 186:28 note "'TD<int>' has been explicitly marked deprecated here"
//@ diag: 273:10 warning "'TD<int>' is deprecated: td"
//@ diag: 186:28 note "'TD<int>' has been explicitly marked deprecated here"
//@ diag: 274:17 warning "'OK<int>' is deprecated: spec"
//@ diag: 188:21 note "'OK<int>' has been explicitly marked deprecated here"
//@ diag: 275:10 warning "'OK<int>' is deprecated: spec"
//@ diag: 188:21 note "'OK<int>' has been explicitly marked deprecated here"
//@ diag: 272:17 warning "'TD<double>' is deprecated: td"
//@ diag: 279:12 note "in instantiation of template class 'ST<double>' requested here"
//@ diag: 186:28 note "'TD<double>' has been explicitly marked deprecated here"
//@ diag: 273:10 warning "'TD<double>' is deprecated: td"
//@ diag: 186:28 note "'TD<double>' has been explicitly marked deprecated here"
//@ diag: 282:18 warning "'DepBase' is deprecated: db"
//@ diag: 281:10 note "'DepBase' has been explicitly marked deprecated here"
//@ diag: 287:19 warning "'DepBase' is deprecated: db"
//@ diag: 281:10 note "'DepBase' has been explicitly marked deprecated here"
//@ diag: 288:12 warning "'DepBase' is deprecated: db"
//@ diag: 281:10 note "'DepBase' has been explicitly marked deprecated here"
//@ diag: 292:21 warning "'DepBase' is deprecated: db"
//@ diag: 281:10 note "'DepBase' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};
union [[deprecated("u")]] OldU {};
struct [[deprecated("f")]] Fwd;
struct __attribute__((deprecated("gnu"))) GnuOld {};

struct SBasic {
  friend struct Old;
  friend Old;
  friend class Old;
  friend union OldU;
  friend OldU;
  friend struct Fwd;
  friend Fwd;
  friend struct GnuOld;
  friend GnuOld;
  friend struct FreshHidden;
};

namespace ns {
  struct [[deprecated("nsold")]] Old {};
  template<class T> struct [[deprecated("nstd")]] TD {};
}
namespace [[deprecated("dns")]] Dns {
  struct Inside {};
  struct [[deprecated("both")]] Both {};
}
struct Outer {
  struct [[deprecated("mcls")]] MCls {};
  template<class T> struct [[deprecated("mtd")]] MTD {};
};
struct SQual {
  friend struct ns::Old;
  friend class ns::Old;
  friend ns::Old;
  friend struct ::Old;
  friend struct Outer::MCls;
  friend struct Dns::Inside;
  friend struct Dns::Both;
  template<class T> friend struct ns::TD;
  friend struct ns::TD<int>;
  friend ns::TD<int>;
  template<class T> friend struct Outer::MTD;
  friend struct Outer::MTD<int>;
  friend Outer::MTD<int>;
};

struct Early;
struct [[deprecated("later")]] Early {};
struct [[deprecated("earlier")]] Later;
struct Later {};
struct Pre;
struct SPre1 {
  friend struct Pre;
};
struct [[deprecated("after")]] Pre {};
struct SPre2 {
  friend struct Early;
  friend struct Later;
  friend struct Pre;
};

template<class T> struct [[deprecated("td")]] TD {};
template<class T> struct OK {};
template<> struct [[deprecated("spec")]] OK<int> {};
template<class T> struct [[deprecated("part")]] OK<T*> {};
template<class T> struct [[deprecated("prim")]] Both {};
template<> struct [[deprecated("expl")]] Both<int> {};
template<class T> struct [[deprecated("part2")]] Both<T*> {};
template<> struct Both<double> {};

struct STmpl {
  template<class T> friend struct TD;
  friend struct TD<char>;
  friend TD<char>;
  friend class TD<int>;
  friend struct OK<char>;
  friend struct OK<int>;
  friend OK<int>;
  friend struct OK<int*>;
  friend struct Both<char>;
  friend struct Both<int>;
  friend struct Both<int*>;
  friend struct Both<double>;
  friend Both<double>;
};

struct TD<char> *elab_p1;
struct OK<int> *elab_p2;

namespace use_ns {
  struct [[deprecated("uold")]] UOld {};
  template<class T> struct [[deprecated("utd")]] UTD {};
}
using use_ns::UOld;
using use_ns::UTD;
struct SUsing {
  friend struct UOld;
  friend UOld;
  template<class T> friend struct UTD;
  friend struct UTD<int>;
  friend UTD<int>;
};

struct [[deprecated("dc")]] DepClass {
  friend struct Old;
  friend Old;
  friend struct TD<char>;
  friend TD<char>;
  friend struct TD<char> *dep_fn_ret();
  friend struct TD<char> *dep_fn_dep() __attribute__((deprecated));
};

template<class T> struct [[deprecated("dt")]] DepTmpl {
  friend struct Old;
  friend struct TD<char>;
  friend struct TD<T>;
};
DepTmpl<int> dep_t;

namespace [[deprecated("depns")]] DepNs {
  struct InDepNs {
    friend struct Old;
    friend struct TD<char>;
  };
}

[[deprecated("dfn")]] void dep_fn() {
  struct Local {
    friend struct Old;
    friend struct TD<char>;
  };
}

void non_dep_fn() {
  struct [[deprecated("loc")]] Loc {};
  struct A {
    friend struct Loc;
    friend Loc;
    friend struct FreshLocal;
  };
}

template<class U> struct ST {
  friend struct Old;
  friend Old;
  friend struct TD<char>;
  friend TD<char>;
  friend struct TD<U>;
  friend TD<U>;
  friend struct OK<U>;
  friend OK<U>;
  friend U;
};
ST<int> st_int;
ST<double> st_dbl;

struct [[deprecated("db")]] DepBase {};
struct Derived : DepBase {
  friend struct DepBase;
  friend DepBase;
  friend struct Derived::DepBase;
  friend Derived::DepBase;
  friend struct ::DepBase;
  friend ::DepBase;
  struct Child {
    friend struct DepBase;
    friend struct Derived::DepBase;
    friend struct ::DepBase;
  };
};
struct OutsideOther {
  friend struct Derived::DepBase;
};
