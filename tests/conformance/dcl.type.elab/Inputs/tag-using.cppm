// Module `tag_using` for tag-beside-type-name-using-module.cpp.
export module tag_using;
export namespace N { struct S {}; }
export namespace M { typedef N::S S; }
export namespace a { using N::S; typedef N::S S; }
export namespace d { using a::S; }
export namespace dk { using N::S; using a::S; }
