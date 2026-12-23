struct Base { template<class U> int o(U*) { return 1; } int o(int) { return 1; } };
struct Other { template<class U> int o(U*) { return 2; } int o(int) { return 2; } };
struct Val { struct Base : Other { }; };
template<class T> struct C;
template<class T> struct C<T*> : T, Base { int f() { return this->Base::o((T*)0); } };
int main() { return C<Val*>().f(); }
