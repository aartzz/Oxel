; Written for tree-sitter-md. How headings nest is worked out in `nested_headings`.
(atx_heading heading_content: (inline) @name) @definition.heading
(setext_heading heading_content: (paragraph) @name) @definition.heading
