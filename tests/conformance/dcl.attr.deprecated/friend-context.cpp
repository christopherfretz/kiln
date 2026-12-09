// [dcl.attr.deprecated]/4, [class.friend] (WP-4848, clang
// ShouldDiagnoseAvailabilityInContext): a friend function or friend function
// template's semantic context is its enclosing namespace (or befriended class
// for a qualified member friend), not the lexical befriending class. Uses of
// deprecated entities in its declarator, template head, and body are checked
// in that semantic context; friend type/class declarations stay in the
// befriending class. Injected-class-names carry no deprecation of their own.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 89:18 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 90:10 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 91:29 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 93:22 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 94:25 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 96:36 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 97:40 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 98:12 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 100:38 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 102:18 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 103:56 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 104:10 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 92:48 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 93:30 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 97:51 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 125:11 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 129:11 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 131:9 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 132:12 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 143:25 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 145:23 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 146:26 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 154:21 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 155:25 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 155:33 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 171:20 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 175:12 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 178:25 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 182:29 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 185:27 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 190:19 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 191:23 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 191:34 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
//@ diag: 195:1 warning "'TDS<int>' is deprecated"
//@ diag: 189:28 note "'TDS<int>' has been explicitly marked deprecated here"
//@ diag: 200:24 warning "'SelfDep' is deprecated: sd"
//@ diag: 197:10 note "'SelfDep' has been explicitly marked deprecated here"
//@ diag: 200:34 warning "'Old' is deprecated: x"
//@ diag: 82:10 note "'Old' has been explicitly marked deprecated here"
struct [[deprecated("x")]] Old {};
template<class T> struct [[deprecated("ft")]] FT {};
template<class T> struct NTF {};
[[deprecated]] void prev_dep(Old*);
template<class T> [[deprecated]] void prev_dep_tmpl(Old*, T);

struct [[deprecated]] DS {
  friend void ff(Old*);
  friend Old ff_ret();
  friend auto ff_trail() -> Old;
  friend void ff_noexcept(int) noexcept(sizeof(Old) > 0);
  friend void ff_def(Old*) { Old x; (void)x; }
  friend void ff_defarg(Old = Old{}) {}
  friend void ff_defarg_only(int = sizeof(Old)) {}
  template<class T> friend void ft(Old*, T);
  template<class T> friend void ft_def(Old*, T) { Old x; (void)x; }
  template<Old* P> friend void ft_nttp();
  template<Old* P> friend void ft_nttp_dep() __attribute__((deprecated));
  template<class T> requires (sizeof(Old) > 0) friend void ft_req(T);
  template<class T> requires (sizeof(Old) > 0) friend void ft_req_dep(T) __attribute__((deprecated));
  friend void f1(Old*), f2(Old*) __attribute__((deprecated));
  friend void f3(Old*) __attribute__((deprecated)), f4(Old*);
  friend Old f5(), f6();
  friend void df1(Old*) __attribute__((deprecated));
  friend void df2(Old*) __attribute__((deprecated)) { Old x; (void)x; }
  template<class T> friend void dft(Old*, T) __attribute__((deprecated));
  friend void prev_dep(Old*);
  template<class T> friend void prev_dep_tmpl(Old*, T);
  friend struct Old;
  friend class Old;
  friend Old;
  template<class T> friend struct FT;
  friend struct FT<int>;
  friend struct NTF<Old>;
  friend FT<int>;
  friend NTF<Old>;
};

struct NonDS {
  friend void ndf(Old*) __attribute__((deprecated));
  friend void ndf_def(Old*) __attribute__((deprecated)) { Old x; (void)x; }
  friend void prev_dep(Old*);
  template<class T> friend void prev_dep_tmpl(Old*, T);
  void m1(Old*), m2(Old*) __attribute__((deprecated));
};

struct Other {
  void mf(Old*);
  [[deprecated("m")]] void dep_mf(Old*);
  Other(Old*);
  operator Old();
};
void Other::dep_mf(Old*) {}

struct [[deprecated("d")]] DeprOther {
  void mf(Old*);
  DeprOther(Old*);
  operator Old();
};

struct [[deprecated]] DSQual {
  friend void Other::mf(Old*);
  friend void Other::dep_mf(Old*);
  friend Other::Other(Old*);
  friend Other::operator Old();
  friend void DeprOther::mf(Old*);
  friend DeprOther::DeprOther(Old*);
  friend DeprOther::operator Old();
};

struct [[deprecated]] Outer {
  struct Inner {
    friend void inf(Old*);
    friend void inf_def(Old*) { Old x; (void)x; }
    friend struct Old;
    friend Old;
  };
};

namespace [[deprecated("ns")]] DN {
  struct InDN {
    friend void nf(Old*);
    friend void nf_def(Old*) { Old x; (void)x; }
    friend struct Old;
    friend Old;
  };
}
namespace DN {
  struct [[deprecated]] InReopenDN {
    friend void fb(Old*);
  };
}

void ext_f(Old*);
[[deprecated]] void dep_fn() {
  struct Local {
    friend void ::ext_f(Old*);
  };
}

template<class T> void g(T, Old*);
template<class T> [[deprecated]] void dg(T, Old*);
struct [[deprecated]] DSSpec {
  friend void g<int>(int, Old*);
  friend void dg<int>(int, Old*);
};

template<class T> struct [[deprecated]] TDS {
  friend void tff(Old*, T);
  friend void tff_def(Old*, T) { Old x; (void)x; }
  friend struct Old;
  friend Old;
};
TDS<int> tds_inst;

struct [[deprecated("sd")]] SelfDep {
  friend bool operator==(const SelfDep&, const SelfDep&) = default;
  friend void swap(SelfDep&, SelfDep&) {}
  friend void swap_q(::SelfDep&, Old*) {}
};
