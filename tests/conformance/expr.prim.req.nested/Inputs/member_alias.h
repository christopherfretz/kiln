// The class of ../p1-member-alias-*-run.cpp: its member function templates
// are defined in member-alias-other.cpp.
struct X {};
template <bool V> struct B { static constexpr bool v = V; };
template <class T> constexpr bool yes() { return true; }
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool var = true;
template <class T> struct M {
  template <class U> using Front = B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }>;
  template <class U> using Skip = B<requires { requires no<T>() && sizeof(U) == 4; }>;
  template <class U> using Rest = B<requires { requires yes<T>() || sizeof(U) == 4; }>;
  template <class U> using Behind = B<requires { requires sizeof(U) == 4 && sizeof(T) == 1; }>;
  template <class U> using Call = B<requires { requires sizeof(U) == 4 && yes<T>(); }>;
  template <class U> using Wait = B<requires { requires sizeof(U) == 4 && var<T>; }>;
  template <class U> static Front<U> front(U);
  template <class U> static Skip<U> skip(U);
  template <class U> static Rest<U> rest(U);
  template <class U> static Behind<U> behind(U);
  template <class U> static Call<U> call(U);
  template <class U> static Wait<U> wait(U);
};
