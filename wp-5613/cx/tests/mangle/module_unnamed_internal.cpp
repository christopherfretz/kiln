// [module.unit]/7, Itanium ABI <module-name> (WP-4239):
// unnamed namespace-scope types without a typedef name for linkage,
// anonymous-namespace tags, and `internal_linkage` classes/class-template
// specializations carry no `W<module>` prefix, while typedef-named unnamed
// tags, externally visible class templates instantiated with unnamed/internal
// arguments, and template-template arguments keep `W<module>`.
export module m;

export void go();

module :private;

struct {
  int a;
  int f() { return a; }
} s1;

typedef struct {
  int a;
} TS;

typedef enum { TE1 } TE;

struct __attribute__((internal_linkage)) ILStruct {};

template <class T> struct Box {
  void mf() {}
};

template <class T> struct __attribute__((internal_linkage)) ILBox {
  void mf() {}
};

namespace N {
typedef struct {
  int a;
} NTS;
} // namespace N

namespace {
struct NamedInAnon {
  int a;
};
typedef struct {
  int a;
} AnonTS;
template <class T> struct AnonBox {
  void mf() {}
};
} // namespace

void t_s1(decltype(s1)) {}
void t_ts(TS) {}
void t_te(TE) {}
void t_ils(ILStruct) {}
void t_nts(N::NTS) {}
void t_anon(NamedInAnon) {}
void t_anon_ts(AnonTS) {}
void t_box_s1(Box<decltype(s1)>) {}
void t_box_anon(Box<NamedInAnon>) {}
void t_anonbox(AnonBox<int>) {}
template <class T> void tmpl(T) {}
template <template <class> class TT> void ttmpl() {}

void go() {
  t_s1(s1);
  t_ts({});
  t_te(TE1);
  t_ils({});
  t_nts({});
  t_anon({});
  t_anon_ts({});
  t_box_s1({});
  t_box_anon({});
  t_anonbox({});
  Box<decltype(s1)>{}.mf();
  Box<NamedInAnon>{}.mf();
  ILBox<int>{}.mf();
  AnonBox<int>{}.mf();
  tmpl(s1);
  tmpl(TS{});
  tmpl(NamedInAnon{});
  tmpl(ILStruct{});
  ttmpl<Box>();
  ttmpl<AnonBox>();
  ttmpl<ILBox>();
  (void)s1.f();
}
