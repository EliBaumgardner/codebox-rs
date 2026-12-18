#pragma once
#include <string>
#include <vector>

// Splits a line into its fields. Two separators in a row hold an empty field between them.
std::vector<std::string> split(const std::string& line, char separator);
