struct Size { int w; int h = 1; };
int use() { Size s{3}; return s.w + s.h; }
int same() { Size s{3, 4}; return s.w + s.h; }
