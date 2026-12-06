namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };

template<class T> struct Initialized {
  bool b;
  constexpr Initialized() : b(HasBar<T>) {}
};
template<class T> struct Assigned {
  bool b;
  constexpr Assigned() { b = HasBar<T>; }
};
template<class T> struct Aggregate { bool b = HasBar<T>; };
template<class T> struct Defaulted {
  bool b = HasBar<T>;
  constexpr Defaulted() = default;
};
struct Nested {
  bool b;
  template<class T> constexpr Nested(T) : b(T{}.b) {}
};

template<class T> requires (Initialized<T>{}.b) int ctor_init(T);
template<class T> requires (Assigned<T>{}.b) int ctor_body(T);
template<class T> requires (Aggregate<T>{}.b) int aggregate(T);
template<class T> requires (Defaulted<T>{}.b) int ctor_default(T);
template<class T> requires (Nested(Initialized<T>{}).b) int nested(T);
template<class T> requires ([] { return HasBar<T>; }()) int closure(T);

#ifdef PROOF
namespace N { void bar(X); }
#endif
#ifdef WARM
constexpr int warm_constructors = Initialized<N::X>{}.b + Assigned<N::X>{}.b +
    Aggregate<N::X>{}.b + Defaulted<N::X>{}.b + Nested(Initialized<N::X>{}).b;
#endif

template<class T> concept Init = requires(T t) { ctor_init(t); };
template<class T> concept Body = requires(T t) { ctor_body(t); };
template<class T> concept Aggr = requires(T t) { aggregate(t); };
template<class T> concept Dmi = requires(T t) { ctor_default(t); };
template<class T> concept Nest = requires(T t) { nested(t); };
template<class T> concept Closure = requires(T t) { closure(t); };

#ifdef PROOF
static_assert(Init<N::X> && Body<N::X> && Aggr<N::X> && Dmi<N::X> && Nest<N::X> && Closure<N::X>);
#else
static_assert(!Init<N::X> && !Body<N::X> && !Aggr<N::X> && !Dmi<N::X> && !Nest<N::X> && !Closure<N::X>);
#endif

template<class T> struct Stable {
  bool b = HasBar<T>;
  constexpr Stable() : b(true) {}
};
template<class T> concept StableInit = Stable<T>{}.b;
template<class T> concept UnevaluatedInit = requires { Initialized<T>{}; Aggregate<T>{}; };
static_assert(StableInit<N::X> && UnevaluatedInit<N::X>);
