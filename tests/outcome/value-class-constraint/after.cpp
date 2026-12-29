struct S { unsigned x = 0; int y = 5; };
template <class T, S V> concept C = true;
template <class T> requires C<T, S{}> int f(T) { return 1; }
int g() { return f(1); }
