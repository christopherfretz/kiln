namespace legacy {
static union { int i; float g; };
inline int f() { return 1; }
}
int use() { return legacy::i + legacy::f(); }
