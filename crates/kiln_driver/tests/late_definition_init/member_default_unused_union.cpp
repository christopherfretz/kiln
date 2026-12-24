int n;
int e() { return ++n; }
union U { int i = e(); float g; };
static U a{};
int main() { return n; }
