namespace legacy {
struct NT { NT(); NT(const NT&); NT(NT&&); NT& operator=(const NT&); NT& operator=(NT&&); ~NT(); };
struct W { struct { NT a; int x; }; union { int b; }; ~W(); };
W::~W() {}
void use() { W w; }
}
