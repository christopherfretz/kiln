using info = decltype(^^int);
namespace newer1 { namespace detail { }
  struct T { using X = int; int m; };
  void on_open();
  void ov(int); void ov(long);
  using A = T;
  template<class U> struct Tm { };
  template<class U> void ft(U);
  enum E { e1 };
}
namespace la = newer1::detail;
template<info R> concept NotNull = R != info{};
template<info R> struct Gen { using Y = int; Y y; };
template<info R> using Al = Gen<R>;
template<info R> requires NotNull<R> void hits() { typename Gen<R>::Y y{}; }
template<info R> struct Tw { using Q = typename Gen<R>::Y; };
template<class C> void ded(C) { typename C::Y y{}; }
void use() {
  hits<^^newer1::T>(); hits<^^newer1::on_open>(); hits<^^newer1::A>(); hits<^^newer1::T::m>();
  hits<^^newer1::detail>(); hits<^^la>(); hits<^^newer1::Tm>(); hits<^^newer1::Tm<newer1::T>>();
  hits<^^newer1::ft>(); hits<^^newer1::ft<int>>(); hits<^^newer1::ft<long>>(); hits<^^newer1::e1>();
  Tw<^^newer1::T>::Q a{}; Al<^^newer1::T> b{}; ded(b); Al<^^newer1::on_open> c{}; ded(c);
}
