struct Tag { friend constexpr int flag(Tag); };
template <class T> struct Inj { friend constexpr int flag(Tag) { return __builtin_is_constant_evaluated()?30:55; } };
int g(){ static const int v=flag(Tag{}); Inj<int> inj; (void)inj; int a[v]; return sizeof a/sizeof *a; }
int main(){ return g(); }
