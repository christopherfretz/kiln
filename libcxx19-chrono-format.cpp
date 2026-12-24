#include <cstdio>
#include <chrono>
#include <format>
#include <string>
int main() { puts(std::format("{:%F %T}", std::chrono::sys_seconds(std::chrono::seconds(86400))).c_str()); }
