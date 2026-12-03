static_assert(sizeof(H::I) == 8);
struct Main { char c; int i; };
static_assert(sizeof(Main) == 6);
#pragma pack(pop)
struct Main2 { char c; int i; };
static_assert(sizeof(Main2) == 8);
void vis_fn() {}
#pragma GCC visibility pop
void after_fn() {}
int main() { H h; h.f(); vis_fn(); after_fn(); }
