static_assert(sizeof(H::I) == 8);
static_assert(sizeof(HQ) == 6);
static_assert(sizeof(HAfter) == 5);
struct Main { char c; int i; };
static_assert(sizeof(Main) == 8);
int main() { HT<int> t; return t.g() == 5 ? 0 : 1; }
