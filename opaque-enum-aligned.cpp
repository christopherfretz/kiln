extern "C" int printf(const char *, ...);
enum E : char;
constexpr int before = sizeof(E);
enum __attribute__((aligned(8))) E : char { A };
int main() { printf("%d %d %d\n", before, (int)alignof(E), (int)sizeof(E)); }
