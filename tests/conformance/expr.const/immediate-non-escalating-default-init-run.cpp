// [expr.const]/18, [class.mem]/10: a non-escalating `constexpr` function
// template specialization (calling `consteval` only with constant arguments)
// referenced in a default member initializer (by `&ok<int>`, function-to-pointer
// decay `ok<int>`, reference binding, member function pointer, class template
// NSDMI, aggregate initialization) or in a default function argument does not
// escalate the constructor or caller, and compiles, links, and executes
// cleanly. An escalating constructor used solely inside a `consteval` context
// also builds and runs when its result is not an immediate pointer. WP-4911.
//@ expect: run
//@ stdout: 18 19 20 21 22 23 24 25 26 27 28 7
extern "C" int printf(const char *, ...);

consteval int sq(int x) { return x * x; }

template <class T>
constexpr int ok(T x) {
  return sq(4) + x;
}

struct Host {
  template <class T>
  constexpr int m(T x) const {
    return sq(4) + x;
  }
};

struct Good {
  int (*p)(int) = &ok<int>;
};

struct GoodDecay {
  int (*p)(int) = ok<int>;
};

struct GoodRef {
  int (&r)(int) = ok<int>;
};

struct GoodPair {
  int x;
  int (*p)(int) = &ok<int>;
};

template <class U>
struct TGood {
  int (*p)(int) = &ok<U>;
};

struct GoodMemPtr {
  int (Host::*p)(int) const = &Host::m<int>;
};

int call_default(int x, int (*p)(int) = &ok<int>) { return p(x); }

// Escalating NSDMI used only inside a consteval context (never emitted).
int gv;
template <class T>
constexpr int esc(T) {
  return sq(gv);
}
struct OnlyConsteval {
  int (*p)(int) = &esc<int>;
};
consteval int use_only_consteval() {
  OnlyConsteval n;
  return n.p ? 7 : 0;
}

int main() {
  Good g;
  GoodDecay gd;
  GoodRef gr;
  Good g_empty{};
  Good g_brace{&ok<int>};
  Good g_paren = Good(&ok<int>);
  GoodPair gp_brace{1};
  GoodPair gp_paren(1);
  TGood<int> tg;
  GoodMemPtr gm;
  Host h;
  int r_ce = use_only_consteval();
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n",
         g.p(2),
         gd.p(3),
         gr.r(4),
         g_empty.p(5),
         g_brace.p(6),
         g_paren.p(7),
         gp_brace.p(8),
         gp_paren.p(9),
         tg.p(10),
         (h.*gm.p)(11),
         call_default(12),
         r_ce);
}
