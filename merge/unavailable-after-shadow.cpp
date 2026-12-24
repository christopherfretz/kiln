namespace p { inline namespace v { int f(int); } }
namespace q { using p::f; }
namespace p { inline namespace v { __attribute__((unavailable)) int f(int); } }
int p::v::f(int) { return 3; }
int main() { return q::f(0) == 3 ? 0 : 1; }
