//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu
namespace n {
struct M {};
bool operator==(M, char*);
__attribute__((target("avx2"))) bool operator==(M, char*);
}
bool operator==(const n::M&, long);
bool k1 = 1 == n::M{};
