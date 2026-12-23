using info = decltype(^^int);
template<class T> consteval bool a(T p) { int loc = 0; T dl = p; struct L { int m; }; auto [x, y] = L2{1, 2}; return ^^p != ^^loc && ^^dl != ^^x && ^^L::m != ^^p; }
