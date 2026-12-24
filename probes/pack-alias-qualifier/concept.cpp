struct B { static int f() { return 1; } };
template <class U> using Alias = B;
template <class... Ts> concept C = requires { (Alias<Ts>::f() + ... + 3); };
int main() { return C<int, long> ? 1 : 2; }
