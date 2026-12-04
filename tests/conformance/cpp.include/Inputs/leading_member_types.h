template<int> struct Result { int value; };
struct Base {
  struct Nested { static constexpr int count = 4; using Type = int; };
};
template<class T> struct Derived : Base {
  using Own = unsigned;
  static constexpr int count = sizeof(T);
  typename Derived::Nested::Type get();
  Result<Derived::Nested::count> make();
  static Own value;
  decltype(count + T::value) expression();
};
template<class T>
typename Derived<T>::Nested::Type Derived<T>::get() { return 1; }
template<class T>
Result<Derived<T>::Nested::count> Derived<T>::make() { return {2}; }
template<class T> typename Derived<T>::Own Derived<T>::value = 3;
template<class T>
decltype(Derived<T>::count + T::value) Derived<T>::expression() { return 4; }

template<class A, class B, class C> struct Triple {};
template<class T> struct Traits { using Z = T; };
template<class T> struct Relink {
  using Alias = Traits<T>;
  template<class U> struct In { using Z = int; };
  static Triple<typename Alias::Z, typename Alias::Z, typename Alias::Z> by_alias();
  static Triple<typename In<T>::Z, typename In<T>::Z, typename In<T>::Z> by_member();
};
template<class T>
Triple<typename Relink<T>::Alias::Z, typename Relink<T>::Alias::Z,
       typename Relink<T>::Alias::Z> Relink<T>::by_alias() { return {}; }
template<class T>
Triple<typename Relink<T>::template In<T>::Z, typename Relink<T>::template In<T>::Z,
       typename Relink<T>::template In<T>::Z> Relink<T>::by_member() { return {}; }
