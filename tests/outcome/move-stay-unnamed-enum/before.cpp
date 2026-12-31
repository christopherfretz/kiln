namespace lib {
namespace {
enum E { value = 3 };
int b() { return value; }
}
int g() { return b(); }
}
