namespace N {
struct X { static constexpr bool value = true; };
}

template<class T> concept HasBar = requires(T t) { bar(t); };

template<class T> struct Member {
  static constexpr bool ok = HasBar<T>;
  int begin() const requires (ok) { return 0; }
};
template<class T> struct Static {
  static constexpr bool ok = HasBar<T>;
  static int check() requires (ok) { return 0; }
};
template<class T> struct Conjoined {
  static constexpr bool ok = HasBar<T>;
  int begin() const requires (T::value && ok) { return 0; }
};
template<class T> struct Templated {
  static constexpr bool ok = HasBar<T>;
  template<class V> int begin() const requires (ok) { return 0; }
};

#ifdef PROOF
namespace N { void bar(X); }
#endif

template<class U> concept Begins = requires(U a) { a.begin(); };
template<class U> concept Checks = requires { U::check(); };
template<class U> concept TemplateBegins = requires(U a) { a.template begin<int>(); };

#ifdef PROOF
static_assert(Begins<Member<N::X>> && Checks<Static<N::X>>);
static_assert(Begins<Conjoined<N::X>> && TemplateBegins<Templated<N::X>>);
#else
static_assert(!Begins<Member<N::X>> && !Checks<Static<N::X>>);
static_assert(!Begins<Conjoined<N::X>> && !TemplateBegins<Templated<N::X>>);
#endif
