
function getScrollBarWidth() {
  let el = document.createElement("div");
  el.style.cssText = "overflow:scroll; visibility:hidden; position:absolute;";
  document.body.appendChild(el);
  let width = el.offsetWidth - el.clientWidth;
  el.remove();
  return width;
}

class TrackSizingParser {
  static INITIAL_CHAR_REGEX = /[a-z-A-Z0-9]/;
  static TOKEN_CHAR_REGEX = /[-\.a-z-A-Z0-9%]/;

  constructor(input, options = { allowFrUnits: true }) {
    this.input = input;
    this.index = 0;
    this.options = options;
  }

  parseList() {
    return this._parseItemList(' ', null);
  }

  parseSingleItem() {
    return this._parseItem();
  }

  _parseItemList(separator, terminator = null) {
    if (!separator) throw new Error('No terminator passed');
    let tokenList = [];
    // console.debug('Parse List', this.index, this.input.slice(this.index));

    while (this.index < this.input.length) {
      const char = this.input[this.index];
      // console.debug(this.index, char);

      // Skip whitespace
      if (char === ' ') { this.index++; continue; }

      if (TrackSizingParser.INITIAL_CHAR_REGEX.test(char)) {
        const token = this._parseItem();
        tokenList.push(token);

        const nextChar = this.input[this.index];
        if ((terminator && nextChar === terminator) || !terminator && !nextChar) {
          return tokenList;
        } else {
          this.index++;
          continue;
        }
      }

      throw new Error(`Invalid start of token ${char}`);
    }
  }

  _parseItem() {
    let token = '';
    // console.debug('Parse Item', this.index, this.input.slice(this.index));

    while (this.index < this.input.length) {
      const char = this.input[this.index];
      // console.debug(this.index, char);

      if (TrackSizingParser.TOKEN_CHAR_REGEX.test(char)) {
        token += char;
        this.index++;
        continue;
      }

      if (char === '(') {
        this.index++;
        const args = this._parseItemList(',', ')');
        this.index++;
        return { kind: 'function', name: token, arguments: args };
      }

      return { kind: 'scalar', ...this._parseScalarItem(token) };
    }
    return { kind: 'scalar', ...this._parseScalarItem(token) };

  }

  _parseScalarItem(item) {
    const res = parseRepetition(item) || parseDimension(item, { allowFrUnits: this.options.allowFrUnits });
    if (!res) throw new Error(`Invalid scalar grid track sizing function ${item}`);
    return res;
  }

}

function parseViewportConstraint(e) {
  if (e.parentNode.classList.contains('viewport')) {
    return {
      width: parseDimension(e.parentNode.style.width || 'max-content'),
      height: parseDimension(e.parentNode.style.height || 'max-content'),
    }
  } else {
    return {
      width: { unit: 'max-content' },
      height: { unit: 'max-content' },
    }
  }
}

function parseRepetition(input) {
  if (input === "auto-fill") return { unit: 'auto-fill' };
  if (input === "auto-fit") return { unit: 'auto-fit' };
  if (/^[0-9]*$/.test(input)) return { 'unit': 'integer', value: parseInt(input, 10) };
  return undefined;
}

function parseDimension(input, options = { allowFrUnits: false }) {
  if (options.allowFrUnits && input.endsWith('fr')) return { unit: 'fraction', value: parseFloat(input.replace('fr', '')) };
  if (input.endsWith('px')) return { unit: 'px', value: parseFloat(input.replace('px', '')) };
  if (input.endsWith('%')) return { unit: 'percent', value: parseFloat(input.replace('%', '')) / 100 };
  if (input === 'auto') return { unit: 'auto' };
  if (input === 'min-content') return { unit: 'min-content' };
  if (input === 'max-content') return { unit: 'max-content' };
  if (input === 'fit-content') return { unit: 'fit-content' };
  if (input === 'stretch') return { unit: 'stretch' };
  if (input === 'content') return { unit: 'content' };
  const fitContentMatch = /^fit-content\((.*)\)$/.exec(input);
  if (fitContentMatch) {
    const arg = fitContentMatch[1].trim();
    if (arg.endsWith('px')) return { unit: 'fit-content-px', value: parseFloat(arg) };
    if (arg.endsWith('%')) return { unit: 'fit-content-percent', value: parseFloat(arg) / 100 };
  }
  return undefined;
}

function parseNumber(input) {
  if (input === '' || isNaN(input)) return undefined;
  return Number(input);
}

function parseRatio(input) {
  if (!input) return undefined;

  if (input.includes('/')) {
    let [width, height] = input.split("/").map(part => parseFloat(part.trim()));
    if (!width || width < 0 || !height || height <= 0) return undefined;
    return width / height;
  }

  let ratio = parseFloat(input);
  if (!ratio || ratio < 0) return undefined;
  return ratio;
}

function parseEnum(input) {
  if (input) return input;
  return undefined;
}

function parseEdges(edges) {
  const left = parseDimension(edges.left);
  const right = parseDimension(edges.right);
  const top = parseDimension(edges.top);
  const bottom = parseDimension(edges.bottom);

  if (!left && !right && !top && !bottom) return undefined;
  return { left, right, top, bottom };
}

function parseSize(size) {
  const width = parseDimension(size.width);
  const height = parseDimension(size.height);

  if (!width && !height) return undefined;
  return { width, height };
}

function parseGaps(style) {
  if (style.gap) {
    const gaps = style.gap.trim().split(/\s+/).map(part => parseDimension(part));
    return { row: gaps[0], column: gaps[1] ?? gaps[0] };
  }
  if (style.rowGap || style.columnGap) {
    return { row: parseDimension(style.rowGap), column: parseDimension(style.columnGap) };
  }
  return undefined;
}


function parseGridTrackDefinitions(input) {
  if (input === '') return undefined;
  return new TrackSizingParser(input).parseList();
}

// Taffy has no font-size, so the `normal` keyword (1em in grid lanes containers) is emitted as a resolved length
function parseFitTolerance(input, computedStyle) {
  if (computedStyle.display !== "grid-lanes") return undefined;
  if (!input || input === "normal") return computedStyle.fontSize;
  return input;
}

function parseGridAutoFlow(input) {
  if (!/column/.test(input) && !/row/.test(input) && !/dense/.test(input)) return undefined;
  const direction = /column/.test(input) ? 'column' : 'row';
  const algorithm = /dense/.test(input) ? 'dense' : 'sparse';
  return { direction, algorithm };
}

function parseGridPosition(input) {
  if (input === 'auto') return { kind: 'auto' };
  if (/^span +\d+$/.test(input)) return { kind: 'span', value: parseInt(input.replace(/[^\d]/g, ''), 10) };
  if (/^-?\d+$/.test(input)) return { kind: 'line', value: parseInt(input, 10) };
  if (/^span +(\d+ +)?[a-zA-Z_][\w-]*( +\d+)?$/.test(input)) return { kind: 'named', value: input };
  if (/^(-?\d+ +)?[a-zA-Z_][\w-]* *(-?\d+)?$/.test(input)) return { kind: 'named', value: input };
  return undefined;
}

// Find the element whose border box the given element's layout position is measured against.
// Out-of-flow (absolute/fixed) elements are positioned relative to their containing block:
// the nearest positioned ancestor, or the test root (which acts as the initial containing
// block) when there is none. All other elements are positioned relative to their parent.
function containingBlockElement(e) {
  const position = getComputedStyle(e).position;
  if (e.id !== "test-root" && (position === "absolute" || position === "fixed")) {
    let ancestor = e.parentElement;
    while (ancestor.id !== "test-root") {
      if (position !== "fixed" && getComputedStyle(ancestor).position !== "static") return ancestor;
      ancestor = ancestor.parentElement;
    }
    return ancestor;
  }
  return e.parentNode;
}

// Resolve logical edge declarations without resolving percentages to used pixel values.
function physicalEdgeStyle(e, direction) {
  const style = document.createElement('div').style;
  for (const property of e.style) {
    const logical = property.match(/^(margin|padding|border|inset)-(inline|block)(?:-(start|end))?(.*)$/);
    if (!logical) {
      style.setProperty(property, e.style.getPropertyValue(property), e.style.getPropertyPriority(property));
      continue;
    }
    const [, prefix, axis, edge, suffix] = logical;
    for (const side of edge ? [edge] : ['start', 'end']) {
      const physical = axis === 'block'
        ? (side === 'start' ? 'top' : 'bottom')
        : ((side === 'start') === (direction !== 'rtl') ? 'left' : 'right');
      const target = prefix === 'inset' ? physical : `${prefix}-${physical}${suffix}`;
      const source = `${prefix}-${axis}-${side}${suffix}`;
      style.setProperty(target, e.style.getPropertyValue(source), e.style.getPropertyPriority(property));
    }
  }
  return style;
}

function describeElement(e) {

  // Get precise, unrounded dimensions for the current element and its position reference
  // (parent for in-flow elements, containing block for out-of-flow elements)
  let boundingRect = e.getBoundingClientRect();
  let containingBlockElementBoundingRect = containingBlockElement(e).getBoundingClientRect();

  const computedStyle = getComputedStyle(e);
  const edgeStyle = physicalEdgeStyle(e, computedStyle.direction);

  return {
    style: {
      display: parseEnum(e.style.display),
      boxSizing: parseEnum(computedStyle.boxSizing),

      // The computed position, not the inline style: the test base stylesheet sets
      // `position: relative` on all divs/spans/imgs, which is what Chrome lays out with,
      // and which no longer matches Taffy's default (`static`).
      position: parseEnum(computedStyle.position),
      direction: parseEnum(computedStyle.direction),

      writingMode: parseEnum(e.style.writingMode),

      cssFloat: parseEnum(e.style.cssFloat),
      clear: parseEnum(e.style.clear),

      textAlign: parseEnum(e.style.textAlign),

      flexDirection: parseEnum(e.style.flexDirection),
      flexWrap: parseEnum(e.style.flexWrap),
      flexLineCount: parseNumber(e.style.flexLineCount),
      overflowX: parseEnum(e.style.overflowX),
      overflowY: parseEnum(e.style.overflowY),
      scrollbarWidth: getScrollBarWidth(),

      contain: parseEnum(e.style.contain),

      alignItems: parseEnum(e.style.alignItems),
      alignSelf: parseEnum(e.style.alignSelf),
      justifyItems: parseEnum(e.style.justifyItems),
      justifySelf: parseEnum(e.style.justifySelf),

      alignContent: parseEnum(e.style.alignContent),
      justifyContent: parseEnum(e.style.justifyContent),

      flexGrow: parseNumber(e.style.flexGrow),
      flexShrink: parseNumber(e.style.flexShrink),
      flexBasis: parseDimension(e.style.flexBasis),

      // Passed through verbatim (Taffy's test harness parses the CSS syntax directly),
      // which preserves line names that TrackSizingParser does not handle
      gridTemplateRows: e.style.gridTemplateRows || undefined,
      gridTemplateColumns: e.style.gridTemplateColumns || undefined,
      gridAutoRows: parseGridTrackDefinitions(e.style.gridAutoRows),
      gridAutoColumns: parseGridTrackDefinitions(e.style.gridAutoColumns),
      gridAutoFlow: parseGridAutoFlow(e.style.gridAutoFlow),
      gridLanesDirection: e.style.gridLanesDirection || undefined,
      fitTolerance: parseFitTolerance(e.style.fitTolerance || e.style.flowTolerance, computedStyle),

      gridRowStart: parseGridPosition(e.style.gridRowStart),
      gridRowEnd: parseGridPosition(e.style.gridRowEnd),
      gridColumnStart: parseGridPosition(e.style.gridColumnStart),
      gridColumnEnd: parseGridPosition(e.style.gridColumnEnd),

      gap: parseGaps(e.style),

      size: parseSize({ width: e.style.width, height: e.style.height }),
      minSize: parseSize({ width: e.style.minWidth, height: e.style.minHeight }),
      maxSize: parseSize({ width: e.style.maxWidth, height: e.style.maxHeight }),
      aspectRatio: parseRatio(e.style.aspectRatio),

      margin: parseEdges({
        left: edgeStyle.marginLeft,
        right: edgeStyle.marginRight,
        top: edgeStyle.marginTop,
        bottom: edgeStyle.marginBottom,
      }),

      padding: parseEdges({
        left: edgeStyle.paddingLeft,
        right: edgeStyle.paddingRight,
        top: edgeStyle.paddingTop,
        bottom: edgeStyle.paddingBottom,
      }),

      border: parseEdges({
        left: edgeStyle.borderLeftWidth,
        right: edgeStyle.borderRightWidth,
        top: edgeStyle.borderTopWidth,
        bottom: edgeStyle.borderBottomWidth,
      }),

      inset: parseEdges({
        left: edgeStyle.left,
        right: edgeStyle.right,
        top: edgeStyle.top,
        bottom: edgeStyle.bottom,
      }),
    },

    // The resolved value of the grid-template-rows/grid-template-columns properties
    // (https://www.w3.org/TR/css-grid-1/#resolved-track-list): the used track sizes and line
    // names of the grid, which Taffy exposes through DetailedGridInfo. Fixtures can opt out
    // with data-test-resolved-track-lists="false" (e.g. overlarge grids, where Taffy's
    // MAX_GRID_TRACKS clamp intentionally differs from Chrome's track limit)
    resolvedGridTemplateRows:
      computedStyle.display === "grid" && e.getAttribute("data-test-resolved-track-lists") !== "false"
        ? computedStyle.gridTemplateRows
        : undefined,
    resolvedGridTemplateColumns:
      computedStyle.display === "grid" && e.getAttribute("data-test-resolved-track-lists") !== "false"
        ? computedStyle.gridTemplateColumns
        : undefined,

    // The textContent is used for generating intrinsic sizing measure funcs
    // So we're only interested in the text content of leaf nodes
    textContent: e.childElementCount === 0 && e.textContent.length && e.textContent !== "\n" ? e.textContent : undefined,

    // The layout of the node in full precision (floating-point)
    unroundedLayout: {
      width: boundingRect.width,
      height: boundingRect.height,
      x: boundingRect.x - containingBlockElementBoundingRect.x,
      y: boundingRect.y - containingBlockElementBoundingRect.y,
      scrollWidth: e.scrollWidth,
      scrollHeight: e.scrollHeight,
      clientWidth: e.clientWidth,
      clientHeight: e.clientHeight,
    },

    // The naively rounded layout of the node. This is equivalent to calling Math.round() on
    // each value in the unrounded layout individually
    naivelyRoundedLayout: {
      width: e.offsetWidth,
      height: e.offsetHeight,
      x: e.offsetLeft + e.parentNode.clientLeft,
      y: e.offsetTop + e.parentNode.clientTop,
      scrollWidth: e.scrollWidth,
      scrollHeight: e.scrollHeight,
      clientWidth: e.clientWidth,
      clientHeight: e.clientHeight,
    },

    // The naive rounding can result in 1px gaps in the layout, so Taffy uses a smarter algorithm to avoid this.
    // Chrome also uses a smarter algorithm, but it doesn't expose the output of that rounding.
    // So we just emulate Taffy's computation here.
    smartRoundedLayout: {
      width: Math.round(boundingRect.right) - Math.round(boundingRect.left),
      height: Math.round(boundingRect.bottom) - Math.round(boundingRect.top),
      x: Math.round(boundingRect.x) - Math.round(containingBlockElementBoundingRect.x),
      y: Math.round(boundingRect.y) - Math.round(containingBlockElementBoundingRect.y),
      scrollWidth: e.scrollWidth,
      scrollHeight: e.scrollHeight,
      clientWidth: e.clientWidth,
      clientHeight: e.clientHeight,
    },

    // Whether the test should enable rounding
    useRounding: e.getAttribute("data-test-rounding") !== "false",

    viewport: parseViewportConstraint(e),

    children: Array.from(e.children).map(c => describeElement(c)),
  };
}

// Check that the test base stylesheet has loaded and is applied. This can be false when the
// document is not fully loaded yet, in which case the styles that implement the body classes
// set below would be missing and every variant would be measured as border-box/ltr.
function assertStylesheetApplied() {
  const previousClassName = document.body.className;
  document.body.className = "content-box rtl";
  const probe = document.createElement("div");
  document.body.appendChild(probe);
  const style = getComputedStyle(probe);
  const applied = style.direction === "rtl" && style.boxSizing === "content-box";
  probe.remove();
  document.body.className = previousClassName;
  if (!applied) {
    throw new Error(`the test base stylesheet is not applied (document readyState: ${document.readyState})`);
  }
}

function getTestData() {
  assertStylesheetApplied();

  document.body.className = "border-box ltr";
  const borderBoxLtrData = describeElement(document.getElementById('test-root'));
  document.body.className = "content-box ltr";
  const contentBoxLtrData = describeElement(document.getElementById('test-root'));
  document.body.className = "border-box rtl";
  const borderBoxRtlData = describeElement(document.getElementById('test-root'));
  document.body.className = "content-box rtl";
  const contentBoxRtlData = describeElement(document.getElementById('test-root'));

  return JSON.stringify({ borderBoxLtrData, contentBoxLtrData, borderBoxRtlData, contentBoxRtlData });
}

// Useful when developing this script. Logs the parsed style to the console when any test fixture is opened in a browser.
window.onload = function () {
  try {
    console.log(describeElement(document.getElementById('test-root')));
  } catch (e) {
    console.error(e);
  }
};
