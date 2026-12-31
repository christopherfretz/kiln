namespace legacy {
struct Sem { int bits; };
static constexpr Sem sem = {8};
template <const Sem &S> struct Box {};
int use(Box<sem>) { return 0; }
int run() { return use({}); }
}
