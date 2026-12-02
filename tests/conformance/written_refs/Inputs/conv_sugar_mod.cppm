export module conv_sugar_mod;
export namespace cn {
struct A { struct Y {}; };
template <class T> struct C {
  using X = typename T::Y;
  operator X() const;
};
template <class T> C<T>::operator typename T::Y() const { return {}; }
}
