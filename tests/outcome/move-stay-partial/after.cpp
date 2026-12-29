namespace old {
template<class T> struct C {};
template<class T> struct C<T*> {};
}
namespace app { int f(old::C<int*>*) { return 1; } }
