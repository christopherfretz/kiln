// Lambdas in templates, generic lambdas, unnamed namespaces and local
// classes (WP-5452 digest input).
namespace {
struct Hidden { int v = 3; int get() const { return v; } };
template <class T> int twice(T t) { return [&](auto x) { return x.get() + t.get(); }(t); }
namespace inner { template <class T> struct Wrap { T t; }; }
}

namespace a {
struct X { int get() const { return 1; } };
int adl(X) { return 4; }
}

template <class T> struct Holder {
  T t;
  auto make() const {
    return [this](auto&& f) { return f(t) + adl(t); };
  }
  template <class U> static auto pick(U u) {
    struct Local { U u; int get() const { return u.get(); } };
    return Local{u}.get();
  }
};

template <class T> concept HasGet = requires(const T& t) { t.get(); adl(t); };
template <class T> using got_t = decltype(T{}.get());
template <class T, class F = decltype([](const T& t) { return adl(t); })>
struct WithFn { got_t<T> g = F{}(T{}); };
auto constrained = []<class U>
  requires HasGet<U>
(U u) { return u.get() + adl(u); };

template <class F, class... Ts> auto apply_all(F f, Ts... ts) { return (f(ts) + ...); }

int run() {
  Holder<a::X> h{};
  auto m = h.make();
  inner::Wrap<Hidden> w{};
  return twice(Hidden{}) + m([](const a::X& x) { return x.get(); }) + Holder<a::X>::pick(Hidden{})
         + apply_all([](auto x) { return x.get(); }, a::X{}, Hidden{}) + w.t.v
         + WithFn<a::X>{}.g + constrained(a::X{});
}
