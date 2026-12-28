// A constraint checked inside another one.
struct A {};
template <class T> concept In = requires(T t) { f(t); };
template <class T> concept Out = requires { requires In<T>; };
template <class T> concept Out2 = sizeof(int[In<T> ? 1 : 2]) == 4;
template <class T> struct X { static int m; }; template <class T> int X<T>::m = Out<T> ? 1 : 2;
template <class T> struct Y { static int m; }; template <class T> int Y<T>::m = Out<T> ? 3 : 4;
template <class T> struct X2 { static int m; }; template <class T> int X2<T>::m = Out2<T> ? 1 : 2;
template <class T> struct Y2 { static int m; }; template <class T> int Y2<T>::m = Out2<T> ? 3 : 4;
template <class T> constexpr int g() { if constexpr (Out2<T>) return 1; else return 2; }
template <class T> struct Z { static int m; }; template <class T> int Z<T>::m = g<T>();
int *p[] = {&X<A>::m, &Y<A>::m, &X2<A>::m, &Y2<A>::m, &Z<A>::m};
void f(A);
int main() { return *p[0] + *p[1] + *p[2] + *p[3]; }
