struct S { unsigned x = 0; int y = 5; };
template <class T, S V> concept C = true;
int g() { return C<int, S{}>; }
