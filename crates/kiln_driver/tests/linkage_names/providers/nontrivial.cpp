namespace legacy {
struct D { ~D(); };
struct W { struct { D x; }; union { int i; }; };
void use() { W w; }
}
