consteval void use(int) { }
template<class T> struct X { consteval { use(1); } };
X<int> x;
