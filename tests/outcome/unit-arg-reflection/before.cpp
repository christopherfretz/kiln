namespace legacy {
static constexpr int sem = 8;
template <auto M> int width() { return 1; }
int use() { return width<^^sem>(); }
}
