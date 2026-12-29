union Word { int i; int j; };
Word use(int v) { return Word{.j = v}; }
