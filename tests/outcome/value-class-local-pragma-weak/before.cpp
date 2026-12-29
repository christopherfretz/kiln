inline auto mk() { struct L { int x = 0; int y = 5; }; return L{}; }
template <auto V> struct Box {};
void w(Box<decltype(mk()){}> *);
#pragma weak w
