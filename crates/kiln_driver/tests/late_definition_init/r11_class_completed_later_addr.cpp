struct A; struct B; extern A a; extern B b;
bool v = (void*)&a != (void*)&b;
struct A { int x; }; struct B { int y; }; A a; B b;
int main() { return v; }
