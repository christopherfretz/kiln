// Explicit instantiations compile every member of the templates, GNU dialect, -fPIC (WP-5911).
//@ expect: run
//@ std: c++23
//@ args: -std=gnu++23 -stdlib=libstdc++ -fPIC
//@ stdout: ok
#include <cstdio>
#include <sstream>
#include <fstream>
#include <spanstream>
#include <syncstream>
#include <iostream>
#include <streambuf>
template class std::basic_stringstream<char>;
template class std::basic_stringbuf<wchar_t>;
template class std::basic_fstream<char>;
template class std::basic_filebuf<char>;
template class std::basic_spanbuf<char>;
template class std::basic_spanstream<char>;
template class std::basic_syncbuf<char>;
template class std::basic_osyncstream<char>;
template class std::basic_iostream<char>;
template class std::basic_streambuf<char>;
int main() { puts("ok"); }
