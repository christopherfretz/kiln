namespace old {
template<class T> struct C {};
template<class T> struct C<T*> {};
int f(C<int*>*) { return 1; }
}
