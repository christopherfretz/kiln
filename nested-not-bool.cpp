// Main rejects at 22 and 19; clang 22/19 and g++ 13/14/16.1 accept (-std=c++20).
template <class T> constexpr int d() { return 1; }
template <class T> concept C = requires { requires true || d<T>(); };
static_assert(C<int>);
int main() {}
