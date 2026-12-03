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
