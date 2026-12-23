import m;
extern "C" int printf(const char *, ...);
int main() { printf("bcp auto %d static %d | ice auto %d static %d\n", bcp_a(), bcp_s(), ice_a(), ice_s()); }
