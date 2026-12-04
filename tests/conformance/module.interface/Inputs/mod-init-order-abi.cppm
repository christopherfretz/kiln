// Module of mod-init-order-abi-run.cpp (WP-4239): exercises dynamic init and
// __cxa_atexit destruction ordering across ordered, inline, variable-template,
// and init_priority variables in a named module unit, alongside static
// functions with lambdas and unnamed internal types in a private fragment.
export module mod_init_abi;

extern "C" int printf(const char *, ...);

export struct Tracker {
  int id;
  Tracker(int i) : id(i) { printf("+%d ", id); }
  ~Tracker() { printf(id == 4 ? "-%d\n" : "-%d ", id); }
};

Tracker ord1(1);
export inline Tracker einl(2);
export template <class T> Tracker vt(3);
inline Tracker prio_inl __attribute__((init_priority(200))) (4);
template <class T> Tracker prio_vt __attribute__((init_priority(300))) (5);
Tracker ord2(6);

export int mod_sum();

module :private;

struct {
  int v;
  int get() const { return v; }
} anon_val{7};

static int sf_lambdas() {
  auto a = [] { return 10; };
  auto b = [] { return 20; };
  return a() + b();
}

static int s_after_sf = [] { return sf_lambdas() + 1; }();

int take_anon(decltype(anon_val) x) { return x.get(); }

int mod_sum() {
  return ord1.id + einl.id + vt<int>.id + prio_inl.id + prio_vt<int>.id + ord2.id
       + take_anon(anon_val) + s_after_sf;
}
