extern int w;
bool v = &w != nullptr;
extern int w __attribute__((weak));
int main() { return v; }
