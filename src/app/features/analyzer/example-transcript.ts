/**
 * The bundled example. This talk was written for this page: no video exists, so nobody's captions
 * are redistributed. Lines break in mid-sentence, as captions do.
 */
export const EXAMPLE_TITLE = "Why bread rises";
export const EXAMPLE_LANGUAGE = "en";

const LINES: ReadonlyArray<readonly [startSeconds: number, text: string]> = [
  [0, "Bread needs four ingredients: flour, water, salt and yeast."],
  [5, "Today I want to show you why a flat lump of dough"],
  [9, "turns into a loaf that is mostly air."],
  [13, "Let's begin with the flour."],
  [16, "Wheat flour contains two proteins that do nothing while they are dry."],
  [22, "Add water, and the proteins link up into long, stretchy strands."],
  [28, "Bakers call that network gluten."],
  [32, "Gluten is what lets the dough stretch without tearing."],
  [38, "Rye flour makes very little gluten, and that is why rye bread is dense."],
  [45, "Now the yeast."],
  [47, "Yeast is alive. Each grain holds thousands of dried cells."],
  [53, "In warm water the cells wake up and look for sugar."],
  [58, "Flour is mostly starch, and enzymes cut the starch into sugar."],
  [64, "The yeast eats the sugar and gives off carbon dioxide and a little alcohol."],
  [71, "The gluten traps the carbon dioxide in small bubbles,"],
  [75, "and the bubbles push the dough up."],
  [79, "That is all that rising is: gas caught in a stretchy net."],
  [85, "Temperature decides how fast this goes."],
  [89, "At 26 degrees the dough doubles in about an hour."],
  [94, "In the fridge the same dough needs a whole night."],
  [99, "A slow rise is worth the wait, because the yeast makes acids as well,"],
  [105, "and those acids give the bread its flavour."],
  [110, "Above 50 degrees the yeast dies, so never use hot water."],
  [116, "Next, kneading."],
  [118, "Kneading lines up the gluten strands and makes the net stronger."],
  [124, "Knead for ten minutes, then stretch a small piece of dough."],
  [130, "If you can almost see through it, the gluten is ready."],
  [136, "No time to knead? Use more water and wait longer."],
  [141, "In a wet dough the gluten strands find each other without your help."],
  [148, "Salt goes in last. It tightens the gluten and slows the yeast down."],
  [155, "Forget the salt, and the dough rises too fast and tastes of nothing."],
  [162, "Then comes the oven."],
  [164, "In the first ten minutes the heat makes every bubble grow."],
  [170, "Bakers call this oven spring."],
  [174, "Steam keeps the crust soft for that time, so the loaf can still expand."],
  [181, "That is why you put a bowl of water in the oven."],
  [186, "At 60 degrees the starch sets, and the crumb keeps its shape."],
  [193, "At 140 degrees the crust turns brown and starts to smell of bread."],
  [200, "Let the loaf cool for an hour before you cut it."],
  [204, "The crumb is still setting, and a hot loaf turns to glue under the knife."],
  [211, "So: flour makes the net, yeast makes the gas, and the oven fixes both in place."],
];

const END_SECONDS = 219;

export function exampleTranscript() {
  return LINES.map(([startSeconds, text], index) => ({
    startSeconds,
    endSeconds: LINES[index + 1]?.[0] ?? END_SECONDS,
    text,
  }));
}
