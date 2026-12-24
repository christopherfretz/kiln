// What an alias template named as a template argument stands for is not followed.
template <class T> struct A;
template <class T> using Alias = A<T>;
template <template <class> class T> constexpr int size_of() { return requires { sizeof(T<int>); } ? 1 : 2; }
template <class T> struct X {
  static int m;
};
template <class T> int X<T>::m = size_of<Alias>();
int r = X<int>::m;
template <class T> struct A {};
int main() { return X<int>::m; }
