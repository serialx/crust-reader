UIIcon UITheme::getFileIcon(std::string_view filename) {
  if (filename.back() == '/') {
    return Folder;
  }
  if (FsHelpers::hasEpubExtension(filename) || FsHelpers::hasXtcExtension(filename)) {
    return Book;
  }
  if (FsHelpers::hasTxtExtension(filename) || FsHelpers::hasMarkdownExtension(filename)) {
    return Text;
  }
  if (FsHelpers::hasImageExtension(filename)) {
    return Image;
  }
  return File;
}
constexpr auto files = [](const char* name, int16_t* width) {
      const auto icon = UITheme::getFileIcon(name);
      // getFileIcon selects one of the five 24px list assets. Avoid
      // constructing a BitmapRef for the other list icon families here.
      static_assert(UIIcon::Folder == 1 && UIIcon::Text == 2 && UIIcon::Image == 3 && UIIcon::Book == 4 &&
                    UIIcon::File == 5);
      static const freeink::Icon* const files[]{&icon_folder_24, &icon_file_text_24, &icon_image_24, &icon_book_24,
                                                &icon_file_24};
      if (width) *width = icon >= UIIcon::Folder && icon <= UIIcon::File ? files[icon - UIIcon::Folder]->w : 0;
      return static_cast<uint8_t>(icon);
    };
constexpr auto library = [](const char* name, int16_t* width) {
      const auto icon = UITheme::getFileIcon(name);
      *width = listIconFor(icon, 32).width;
      return static_cast<uint8_t>(icon);
    };
